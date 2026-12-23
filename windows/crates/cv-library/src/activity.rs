//! `activity.py`: what happened to each clip, in words and times.

use std::path::Path;

use cv_core::{EngineError, JobState, Object, Result};

use crate::{Clock, Logbook, Storage};

/// (level, source, message, help, action) of a problem code, `PROBLEMS`.
pub type Problem = (&'static str, &'static str, &'static str, &'static str, &'static str);

pub fn known_problem(code: &str) -> Option<Problem> {
    todo!()
}

/// The records of one attempt at a clip. No method can fail or disturb the work.
pub struct Run<'a> {
    #[allow(dead_code)]
    storage: &'a Storage,
}

impl<'a> Run<'a> {
    pub fn new(storage: &'a Storage, job: &Object, log: &'a Logbook, clock: Clock) -> Self {
        todo!()
    }

    /// Begins a stage: probing, game, vision, audio, hud, synthesis or embedding.
    pub fn enter(&mut self, key: &str) {
        todo!()
    }

    /// The stage has real work to do and is not only reading a stored result.
    pub fn work(&mut self) {
        todo!()
    }

    pub fn skip(&mut self) {
        todo!()
    }

    pub fn hud_failed(&mut self, error: &EngineError) {
        todo!()
    }

    pub fn missing(&mut self) {
        todo!()
    }

    pub fn cancelled(&mut self) {
        todo!()
    }

    pub fn failed(&mut self, error: &EngineError) {
        todo!()
    }

    pub fn complete(&mut self, metadata: &Object) {
        todo!()
    }

    pub fn close(&mut self) {
        todo!()
    }
}

/// A problem code for an error. `extra` is what a tool printed.
pub fn diagnose(name: &str, message: &str, stage: &str, extra: &str) -> &'static str {
    todo!()
}

/// `diagnose` for an error, or "source_missing" if the clip's file is gone.
pub fn problem(error: &EngineError, stage: &str, source: Option<&Path>) -> &'static str {
    todo!()
}

/// `{text, action}` for a job that needs the person.
pub fn help_for(state: JobState, code: &str, message: &str, known: &str) -> Option<Object> {
    todo!()
}

/// A duration in words.
pub fn length(seconds: f64) -> String {
    todo!()
}

/// `1 clip`, `1,200 clips`
pub fn count(n: i64, noun: &str) -> String {
    todo!()
}

/// Jobs with what a list needs. No states means every state.
pub fn job_rows(storage: &Storage, states: &[JobState], job: Option<i64>) -> Result<Vec<Object>> {
    todo!()
}

/// Everything the activity pane shows about one clip. `models` holds (id, name to show),
/// which Python takes from `DEFAULT_MODELS`.
pub fn job_activity(storage: &Storage, log: &Logbook, job: i64, models: &[(&str, &str)]) -> Result<Object> {
    todo!()
}
