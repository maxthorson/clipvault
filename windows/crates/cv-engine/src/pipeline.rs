//! `pipeline.py`: takes one clip through every stage and keeps each stage's result.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use cv_core::{
    Cancel, ClipEvidence, EngineError, JobState, Json, Object, ProbeResult, ProviderIdentity, Result, Transcript,
    pyjson, pytext,
};
use cv_library::activity::Run;
use cv_library::{Clock, Logbook, Storage, paths, recorders};
use cv_rules::{games, hud, places, synthesis, taxonomy};
use cv_vision::ocr;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::media::{Media, TIMELINE_SAMPLE_INTERVAL_SECONDS};
use crate::providers::Providers;

/// Frames in one question to the vision model.
pub const VISION_CHUNK_SIZE: usize = 6;
pub const SYNTHESIS_VERSION: &str = "synthesis-v7-context";
pub const PROBE_VERSION: &str = "media-v3:";

const SEGMENT_SECONDS: f64 = VISION_CHUNK_SIZE as f64 * TIMELINE_SAMPLE_INTERVAL_SECONDS;

/// `time.monotonic`
pub fn monotonic() -> Clock {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    LazyLock::force(&START);
    Arc::new(|| START.elapsed().as_secs_f64())
}

pub struct IndexEngine<'a> {
    pub storage: &'a Storage,
    pub media: &'a Media,
    pub providers: &'a Providers,
    pub progress: &'a (dyn Fn(Json) + Sync),
    pub cancel: &'a dyn Cancel,
    pub log: &'a Logbook,
}

/// One job on its way through the stages.
struct Work<'a> {
    id: i64,
    clip: i64,
    filename: String,
    source: PathBuf,
    fingerprint: String,
    folder: PathBuf,
    run: Run<'a>,
}

impl<'a> IndexEngine<'a> {
    /// Returns the job as stored. A clip that fails is reported in the job, not as an error.
    pub fn run_job(&self, job: i64) -> Result<Object> {
        let stored = || {
            let unknown = || EngineError::key(&format!("unknown job {job}"));
            self.storage.get_job(job)?.ok_or_else(unknown)
        };
        let found = stored()?;
        let text = |key: &str| found.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
        let mut work = Work {
            id: job,
            clip: found.get("clip_id").and_then(Json::as_i64).unwrap_or_default(),
            filename: text("filename"),
            source: text("filepath").into(),
            fingerprint: text("fingerprint"),
            folder: self.storage.data_dir.join("temp").join(format!("job-{job}")),
            run: Run::new(self.storage, &found, self.log, monotonic()),
        };
        let ended = match self.stages(&mut work) {
            Ok(()) => Ok(()),
            Err(error) if error.is("IndexingCancelled") => {
                self.transition(job, JobState::Cancelled, "", "", false).map(|()| work.run.cancelled())
            }
            Err(error) => self
                .transition(job, JobState::FailedRetryable, error.code, &error.message, false)
                .map(|()| work.run.failed(&error)),
        };
        let result = ended.and_then(|()| stored());
        work.run.close();
        if work.folder.exists() {
            let _ = fs::remove_dir_all(&work.folder);
        }
        result
    }

    /// Every queued job, and those whose failure may pass.
    pub fn run_queued(&self) -> Result<Vec<Object>> {
        let jobs = self.storage.list_jobs(&[JobState::Queued, JobState::FailedRetryable], None)?;
        jobs.iter().filter_map(|job| job.get("id").and_then(Json::as_i64)).map(|job| self.run_job(job)).collect()
    }

    fn transition(&self, job: i64, state: JobState, code: &str, message: &str, attempt: bool) -> Result<()> {
        self.storage.transition_job(job, state, code, message, attempt)?;
        (self.progress)(json!({"phase": "jobStage", "jobId": job, "state": state.as_str()}));
        Ok(())
    }

    fn enter(&self, work: &Work, state: JobState) -> Result<()> {
        self.transition(work.id, state, "", "", false)
    }

    /// A stage's stored payload, if the clip, the model and the version are still the same.
    fn kept(&self, work: &Work, stage: &str, identity: &ProviderIdentity, version: &str) -> Result<Option<Object>> {
        let found = self.storage.get_artifact(work.clip, stage)?;
        Ok(found.filter(|found| matches(found, &work.fingerprint, identity, version)).map(payload))
    }

    fn keep(
        &self,
        work: &Work,
        stage: &str,
        identity: &ProviderIdentity,
        payload: &Object,
        version: &str,
        vector: Option<&[f64]>,
    ) -> Result<()> {
        let payload = Json::Object(payload.clone());
        self.storage.put_artifact(work.clip, stage, &work.fingerprint, identity, &payload, version, vector)
    }

    fn stages(&self, work: &mut Work<'a>) -> Result<()> {
        if !work.source.exists() {
            let source = work.source.to_string_lossy();
            self.transition(work.id, JobState::Unavailable, "source_missing", &source, false)?;
            work.run.missing();
            return Ok(());
        }
        self.transition(work.id, JobState::Probing, "", "", true)?;
        work.run.enter("probing");
        self.cancel.check()?;
        let name = paths::name(&work.source);
        let probe = self.probe(work, &name)?;
        let mut thumbnail = self.storage.data_dir.join("thumbnails").join(format!("{}.jpg", work.clip));

        work.run.enter("game");
        let mut frames = None;
        let identification = self.identify(work, &name, &probe, &mut frames)?;
        let game = string(&identification, "game");

        work.run.enter("vision");
        let vision_version = vision_version(&game, self.media.frame_width);
        let (evidence, segments) = self.describe(work, &probe, &game, &vision_version, frames, &mut thumbnail)?;

        work.run.enter("audio");
        let transcript = self.listen(work, &probe)?;

        work.run.enter("synthesis");
        self.cancel.check()?;
        let (vision, speech) = (self.providers.vision.identity(), self.providers.transcription.identity());
        let taxonomy_version = taxonomy_version(&vision, &vision_version, &game);
        let tags = self.tags(work, &evidence, &game, &taxonomy_version)?;

        work.run.enter("hud");
        self.cancel.check()?;
        let facts = self.hud(work, &probe, &game, &segments, &vision_version)?;
        let mut facts = hud::corroborate(&facts, &segments, SEGMENT_SECONDS);
        facts.insert("game_source".into(), identification.get("source").cloned().unwrap_or_default());

        work.run.enter("synthesis");
        let said = json!([probe.recording, facts, transcript]);
        let version = [
            SYNTHESIS_VERSION,
            &vision_version,
            &vision.provider,
            &vision.model_id,
            &vision.model_revision,
            &speech.provider,
            &speech.model_id,
            &speech.model_revision,
            &taxonomy_version,
            &sha256(&pyjson::dumps(&said, pyjson::SORTED), 20),
        ]
        .join("|");
        let metadata = match self.kept(work, "synthesis", &system(), &version)? {
            Some(metadata) => metadata,
            None => {
                work.run.work();
                self.cancel.check()?;
                self.enter(work, JobState::Synthesizing)?;
                if !thumbnail.exists() {
                    thumbnail = self.media.extract_thumbnail(&work.source, &thumbnail, probe.duration)?;
                }
                let picture = thumbnail.to_string_lossy();
                let metadata = synthesis::synthesize(
                    &work.filename,
                    &evidence,
                    &transcript,
                    probe.duration,
                    &picture,
                    Some(&tags),
                );
                let metadata = hud::describe(&metadata, &game, &probe.recording, &facts, probe.duration);
                self.keep(work, "synthesis", &system(), &metadata, &version, None)?;
                metadata
            }
        };

        work.run.enter("embedding");
        self.cancel.check()?;
        self.enter(work, JobState::Embedding)?;
        let identity = self.providers.embedding.identity();
        let mut vector = vec![];
        if self.kept(work, "embedding", &identity, &version)?.is_none() {
            work.run.work();
            let mut document = string(&metadata, "summary");
            if !transcript.is_empty() {
                document += " Spoken: ";
                document += &transcript;
            }
            let embedded = self.providers.embedding.embed(&[document])?;
            let none = || EngineError::new("IndexError", "list index out of range");
            vector = embedded.vectors.into_iter().next().ok_or_else(none)?;
            let size = object(json!({"dimension": embedded.dimension}));
            self.keep(work, "embedding", &identity, &size, &version, Some(&vector))?;
        }
        self.storage.complete_clip(work.clip, &metadata, &vector)?;
        self.enter(work, JobState::Complete)?;
        work.run.complete(&metadata);
        Ok(())
    }

    fn probe(&self, work: &mut Work, name: &str) -> Result<ProbeResult> {
        let version = format!("{PROBE_VERSION}{name}");
        let mut kept = self.kept(work, "probe", &system(), &version)?;
        if kept.is_none() {
            // Recorder support changed how other apps' files are read. SteelSeries
            // files read the same, so their older results stand.
            let older = self.kept(work, "probe", &system(), &format!("media-v2:{name}"))?;
            kept = older.filter(|probe| probe["recording"]["media"]["recorder"] == "SteelSeries Moments");
        }
        if let Some(kept) = kept {
            return Ok(ProbeResult {
                duration: kept.get("duration").and_then(Json::as_f64).unwrap_or_default(),
                audio_streams: kept.get("audio_streams").and_then(Json::as_u64).unwrap_or_default() as usize,
                recording: kept.get("recording").and_then(Json::as_object).cloned().unwrap_or_default(),
            });
        }
        work.run.work();
        let probe = self.media.probe(&work.source)?;
        let payload = object(json!({
            "duration": probe.duration, "audio_streams": probe.audio_streams, "recording": probe.recording,
        }));
        self.keep(work, "probe", &system(), &payload, &version, None)?;
        Ok(probe)
    }

    fn frames(&self, work: &Work, probe: &ProbeResult) -> Result<Vec<PathBuf>> {
        self.media.extract_frames(&work.source, &work.folder.join("frames"), probe.duration)
    }

    fn identify(
        &self,
        work: &mut Work,
        name: &str,
        probe: &ProbeResult,
        frames: &mut Option<Vec<PathBuf>>,
    ) -> Result<Object> {
        let identity = self.providers.vision.identity();
        let suffix = format!(":{name}:{}", self.media.frame_width);
        let version = format!("{}{suffix}{}", games::VERSION, games::label_key(name, &probe.recording));
        if let Some(kept) = self.kept(work, "game-identification", &identity, &version)? {
            return Ok(kept);
        }
        let mut earlier = None;
        for older in games::COMPATIBLE {
            if earlier.is_none() {
                earlier = self.kept(work, "game-identification", &identity, &format!("{older}{suffix}"))?;
            }
        }
        if let Some(earlier) = earlier.take_if(|earlier| games::settled(earlier)) {
            return Ok(earlier);
        }
        work.run.work();
        self.cancel.check()?;
        self.enter(work, JobState::ExtractingFrames)?;
        let pictures = &*frames.insert(self.frames(work, probe)?);
        self.cancel.check()?;
        self.enter(work, JobState::AnalyzingVision)?;
        let layout = cv_vision::games::visual_vote(pictures)?;
        let vision = &*self.providers.vision;
        let found = games::identify(name, &probe.recording, pictures, &layout, vision, self.cancel, earlier.as_ref())?;
        self.keep(work, "game-identification", &identity, &found, &version, None)?;
        Ok(found)
    }

    /// What the vision model saw: in the whole clip, and in each part of it.
    fn describe(
        &self,
        work: &mut Work,
        probe: &ProbeResult,
        game: &str,
        version: &str,
        frames: Option<Vec<PathBuf>>,
        thumbnail: &mut PathBuf,
    ) -> Result<(ClipEvidence, Vec<ClipEvidence>)> {
        let identity = self.providers.vision.identity();
        let stage = |index: usize| format!("vision-segment-{index:06}");
        let kept = self.kept(work, "vision", &identity, version)?;
        if let Some(kept) = kept.filter(|kept| kept.contains_key("moments")) {
            let count = kept.get("segment_count").and_then(Json::as_u64).unwrap_or(0) as usize;
            let mut segments = vec![];
            for index in 1..=count {
                let part = self.kept(work, &stage(index), &identity, version)?;
                segments.push(part.map_or_else(ClipEvidence::default, |part| ClipEvidence::from_object(&part)));
            }
            return Ok((ClipEvidence::from_object(&kept), segments));
        }
        work.run.work();
        let frames = match frames {
            Some(frames) => frames,
            None => {
                self.enter(work, JobState::ExtractingFrames)?;
                let frames = self.frames(work, probe)?;
                self.enter(work, JobState::AnalyzingVision)?;
                frames
            }
        };
        *thumbnail = self.media.extract_thumbnail(&work.source, thumbnail, probe.duration)?;
        let count = frames.len().div_ceil(VISION_CHUNK_SIZE);
        let mut segments = vec![];
        for (index, group) in (1..).zip(frames.chunks(VISION_CHUNK_SIZE)) {
            self.cancel.check()?;
            let kept = self.kept(work, &stage(index), &identity, version)?;
            let cached = kept.is_some();
            let part = match kept {
                Some(kept) => ClipEvidence::from_object(&kept),
                None => {
                    let prompt = format!(
                        "{}\nIdentified game: {game}. {} \
                         Use that game value or Unknown; do not substitute another title. \
                         Segment {index} of {count}; preserve chronology.",
                        synthesis::VISION_PROMPT,
                        games::instruction(game),
                    );
                    let part = self.providers.vision.analyze(group, &prompt)?;
                    let mut payload = part.to_object();
                    payload.extend(object(json!({
                        "segment_index": index, "segment_count": count, "sample_count": group.len(),
                    })));
                    self.keep(work, &stage(index), &identity, &payload, version, None)?;
                    part
                }
            };
            segments.push(part);
            (self.progress)(json!({
                "phase": "visionSegment", "jobId": work.id, "completed": index, "total": count,
                "sampleCount": frames.len(), "cached": cached,
            }));
            // The segment is safely stored before a stop is honored.
            self.cancel.check()?;
        }
        let evidence = synthesis::merge_clip_evidence(&segments);
        let moments: Vec<Json> = (0..).zip(&segments).map(|(i, part)| moment(part, i, probe.duration)).collect();
        let mut payload = evidence.to_object();
        payload.extend(object(json!({
            "timeline_sample_interval_seconds": TIMELINE_SAMPLE_INTERVAL_SECONDS,
            "sample_count": frames.len(), "segment_count": count, "moments": moments,
        })));
        self.keep(work, "vision", &identity, &payload, version, None)?;
        Ok((evidence, segments))
    }

    fn listen(&self, work: &mut Work, probe: &ProbeResult) -> Result<String> {
        let identity = self.providers.transcription.identity();
        let kept = self.kept(work, "transcript", &identity, "")?;
        let whole =
            |kept: &Object| kept.contains_key("segments") && kept.get("tracks") == Some(&json!(probe.audio_streams));
        if let Some(kept) = kept.filter(whole) {
            return Ok(kept.get("text").map_or_else(String::new, pytext::str));
        }
        work.run.work();
        self.cancel.check()?;
        self.enter(work, JobState::ExtractingAudio)?;
        let tracks = self.media.extract_audio(&work.source, &work.folder.join("audio"), probe.audio_streams)?;
        self.enter(work, JobState::Transcribing)?;
        let names = probe.recording.get("tracks").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
        let separate = names.iter().any(|name| ["Game", "Mic", "Chat", "Desktop"].iter().any(|known| name == known));
        let mut transcripts = vec![];
        for (index, track) in tracks.iter().enumerate() {
            self.cancel.check()?;
            // A mix repeats the separate tracks, so its lines would appear twice.
            let mix = separate && names.get(index).is_some_and(|name| name == recorders::MIX);
            transcripts.push(match mix {
                true => Transcript::default(),
                false => self.providers.transcription.transcribe(track, "en")?,
            });
        }
        let mut said: Vec<String> = vec![];
        let mut seen: Vec<String> = vec![];
        for text in transcripts.iter().map(|transcript| pytext::strip(&transcript.text)) {
            let folded = pytext::casefold(text);
            if !text.is_empty() && !seen.contains(&folded) {
                seen.push(folded);
                said.push(text.into());
            }
        }
        let text = said.join(" | ");
        let payload = object(json!({
            "text": text, "segments": transcript_segments(&transcripts), "tracks": tracks.len(), "language": "en",
        }));
        self.keep(work, "transcript", &identity, &payload, "", None)?;
        Ok(text)
    }

    fn tags(&self, work: &mut Work, evidence: &ClipEvidence, game: &str, version: &str) -> Result<Vec<String>> {
        let identity = ProviderIdentity::new("clipvault-taxonomy", taxonomy::DECISION_PROVIDER);
        let kept = self.kept(work, "taxonomy", &identity, version)?;
        let found = match kept.filter(|kept| kept.contains_key("assignments")) {
            Some(kept) => kept,
            None => {
                work.run.work();
                let found = taxonomy::classify(evidence, game);
                let rows = |key: &str| found.get(key).and_then(Json::as_array).cloned().unwrap_or_default();
                self.storage.register_taxonomy(taxonomy::VERSION, &taxonomy::definition())?;
                self.storage.replace_tag_assignments(work.clip, taxonomy::VERSION, &rows("assignments"))?;
                self.storage.record_tag_proposals(work.clip, taxonomy::VERSION, &rows("proposals"))?;
                self.keep(work, "taxonomy", &identity, &found, version, None)?;
                found
            }
        };
        let tags = found.get("tags").and_then(Json::as_array);
        Ok(tags.into_iter().flatten().map(pytext::str).collect())
    }

    fn hud(
        &self,
        work: &mut Work,
        probe: &ProbeResult,
        game: &str,
        segments: &[ClipEvidence],
        vision_version: &str,
    ) -> Result<Object> {
        let reader = ocr::path().is_some();
        let read: Vec<Json> =
            segments.iter().map(|part| json!([part.onscreen_text, part.locations, part.notable])).collect();
        let key = sha256(&pyjson::dumps(&read.into(), pyjson::PLAIN), 16);
        let reads = if reader { "True" } else { "False" };
        let version = format!("{}:{}:{vision_version}:{key}:{reads}", hud::VERSION, places::VERSION);
        if let Some(kept) = self.kept(work, "hud", &system(), &version)? {
            return Ok(kept);
        }
        work.run.work();
        let mut facts = object(json!({"events": [], "map": "", "ocr": false}));
        if reader {
            (self.progress)(json!({"phase": "hud", "jobId": work.id}));
            let media = Media::with(self.media.ffmpeg.clone(), self.media.ffprobe.clone(), 1920);
            let samples = media.extract_frames(&work.source, &work.folder.join("hud"), probe.duration)?;
            match cv_vision::hud::scan(&samples, game, self.cancel, segments, SEGMENT_SECONDS) {
                Ok(found) => facts = found,
                Err(error) if error.is("SubprocessError") || error.is("OSError") => {
                    (self.progress)(json!({"phase": "hudFailed", "message": error.message}));
                    work.run.hud_failed(&error);
                }
                Err(error) => return Err(error),
            }
        } else {
            work.run.skip();
        }
        if facts.get("ocr").is_some_and(pytext::truthy) {
            self.keep(work, "hud", &system(), &facts, &version, None)?;
        }
        Ok(facts)
    }
}

/// `SYSTEM_IDENTITY`
fn system() -> ProviderIdentity {
    ProviderIdentity::new("clipvault", "pipeline")
}

fn object(value: Json) -> Object {
    match value {
        Json::Object(found) => found,
        _ => Object::new(),
    }
}

fn string(values: &Object, key: &str) -> String {
    values.get(key).map_or_else(String::new, pytext::str)
}

fn payload(mut artifact: Object) -> Object {
    artifact.get_mut("payload").map_or_else(Object::new, |payload| object(payload.take()))
}

fn matches(artifact: &Object, fingerprint: &str, identity: &ProviderIdentity, version: &str) -> bool {
    [
        ("input_fingerprint", fingerprint),
        ("provider", &identity.provider),
        ("model_id", &identity.model_id),
        ("model_revision", &identity.model_revision),
        ("quantization", &identity.quantization),
        ("prompt_version", version),
    ]
    .iter()
    .all(|(key, value)| artifact.get(*key).is_some_and(|found| found == value))
}

fn sha256(text: &str, letters: usize) -> String {
    let hash: String = Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect();
    hash[..letters].into()
}

fn vision_version(game: &str, frame_width: u32) -> String {
    format!(
        "{}|game={}|chunk={VISION_CHUNK_SIZE}|sample-interval={}|frame-width={frame_width}",
        synthesis::VISION_PROMPT_VERSION,
        pytext::casefold(game),
        pytext::float(TIMELINE_SAMPLE_INTERVAL_SECONDS),
    )
}

fn taxonomy_version(vision: &ProviderIdentity, vision_version: &str, game: &str) -> String {
    [
        taxonomy::VERSION,
        taxonomy::DECISION_PROVIDER,
        taxonomy::NOVELTY_PROVIDER,
        &format!("definition={}", sha256(&pyjson::dumps(&taxonomy::definition(), pyjson::SORTED_COMPACT), 16)),
        &format!("game={}", pytext::casefold(game)),
        vision_version,
        &vision.provider,
        &vision.model_id,
        &vision.model_revision,
    ]
    .join("|")
}

fn moment(part: &ClipEvidence, index: usize, duration: f64) -> Json {
    let notable = part.notable.iter().find(|value| !pytext::strip(value).is_empty()).map(String::as_str);
    let choices = [notable.unwrap_or(""), pytext::strip(&part.action), pytext::strip(&part.scene)];
    let title = choices.into_iter().find(|text| !text.is_empty()).unwrap_or("Visual moment");
    let end = ((index + 1) as f64 * SEGMENT_SECONDS).min(duration);
    json!({
        "start": pytext::round(index as f64 * SEGMENT_SECONDS, 3), "end": pytext::round(end, 3),
        "title": title, "kind": "visual",
    })
}

fn transcript_segments(transcripts: &[Transcript]) -> Vec<Json> {
    let seconds = |value: Option<&Json>, default: f64| match value {
        None => Some(default),
        Some(Json::String(text)) => pytext::strip(text).parse().ok(),
        Some(Json::Bool(value)) => Some(f64::from(u8::from(*value))),
        Some(value) => value.as_f64(),
    };
    let mut segments = vec![];
    for (track, transcript) in transcripts.iter().enumerate() {
        for value in transcript.segments.iter().filter_map(Json::as_object) {
            let text = value.get("text").map_or_else(String::new, pytext::str);
            let text = pytext::strip(&text);
            if text.is_empty() {
                continue;
            }
            let Some(start) = seconds(value.get("start"), 0.0).map(|start| start.max(0.0)) else { continue };
            let Some(end) = seconds(value.get("end"), start).map(|end| end.max(start)) else { continue };
            let (start, end) = (pytext::round(start, 3), pytext::round(end, 3));
            segments.push(((start, track, end), json!({"start": start, "end": end, "text": text, "track": track})));
        }
    }
    segments.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    segments.into_iter().map(|(_, segment)| segment).collect()
}
