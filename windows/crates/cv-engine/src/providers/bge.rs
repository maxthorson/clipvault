//! The search model, on the processor. The same weights as on the Mac, so vectors from
//! both can be compared.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use candle_core::{Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config, DTYPE};
use cv_core::{EmbeddingBatch, EmbeddingProvider, EngineError, EventHook, ProviderIdentity, Result};
use serde_json::json;
use tokenizers::Tokenizer;

use super::Reports;

const MODEL: &str = "bge-small";
/// Tokens between the two that BERT adds.
const WINDOW: usize = 480;

pub struct BgeCpu {
    folder: PathBuf,
    model: Mutex<Option<Bert>>,
    reports: Reports,
}

struct Bert {
    tokenizer: Tokenizer,
    model: BertModel,
}

impl BgeCpu {
    pub fn new(folder: &Path) -> Self {
        Self { folder: folder.into(), model: Mutex::default(), reports: Reports::default() }
    }

    fn open(&self) -> Result<Bert> {
        let began = Instant::now();
        let failed =
            |error: candle_core::Error| EngineError::runtime(format!("The search model could not be read: {error}"));
        let read = |name: &str| {
            std::fs::read(self.folder.join(name)).map_err(|e| EngineError::file(&e, &self.folder.join(name)))
        };
        let config: Config = serde_json::from_slice(&read("config.json")?).map_err(|error| {
            EngineError::runtime(format!("The search model's config.json could not be read: {error}"))
        })?;
        let tokenizer = Tokenizer::from_bytes(read("tokenizer.json")?)
            .map_err(|error| EngineError::runtime(format!("The search model's words could not be read: {error}")))?;
        let weights =
            candle_core::safetensors::load_buffer(&read("model.safetensors")?, &Device::Cpu).map_err(failed)?;
        let weights = VarBuilder::from_tensors(weights, DTYPE, &Device::Cpu);
        let model = BertModel::load(weights, &config).map_err(failed)?;
        let facts = json!({"model": MODEL, "seconds": began.elapsed().as_secs_f64(), "memory": null});
        self.reports.send("loaded", facts.as_object().expect("an object").clone());
        Ok(Bert { tokenizer, model })
    }
}

impl EmbeddingProvider for BgeCpu {
    fn identity(&self) -> ProviderIdentity {
        ProviderIdentity { model_revision: "bge-window480-v2".into(), ..ProviderIdentity::new("candle", MODEL) }
    }

    fn embed(&self, texts: &[String]) -> Result<EmbeddingBatch> {
        let mut model = self.model.lock().unwrap();
        if model.is_none() {
            *model = Some(self.open()?);
        }
        let model = model.as_ref().expect("just opened");
        let vectors = texts.iter().map(|text| model.embed(text)).collect::<Result<Vec<_>>>()?;
        Ok(EmbeddingBatch { dimension: vectors.first().map_or(0, Vec::len), vectors })
    }

    fn set_event_hook(&self, hook: EventHook) {
        self.reports.set(hook);
    }

    fn load(&self) -> Result<()> {
        let mut model = self.model.lock().unwrap();
        if model.is_none() {
            *model = Some(self.open()?);
        }
        Ok(())
    }

    fn unload(&self) {
        if self.model.lock().unwrap().take().is_some() {
            self.reports.send("unloaded", json!({"model": MODEL}).as_object().expect("an object").clone());
        }
    }

    fn is_loaded(&self) -> bool {
        self.model.try_lock().map_or(true, |model| model.is_some())
    }
}

impl Bert {
    fn embed(&self, text: &str) -> Result<Vec<f64>> {
        let special = |name: &str| {
            let id = self.tokenizer.token_to_id(name);
            id.ok_or_else(|| EngineError::runtime(format!("The search model has no {name} token")))
        };
        let (first, last) = (special("[CLS]")?, special("[SEP]")?);
        let mut tokenizer = self.tokenizer.clone();
        // The file asks for 512 tokens. Longer text is read in windows instead.
        let _ = tokenizer.with_truncation(None);
        tokenizer.with_padding(None);
        let words = tokenizer
            .encode(text, false)
            .map_err(|error| EngineError::runtime(format!("The search model could not split the text: {error}")))?;
        let mut total: Vec<f64> = vec![];
        for (window, weight) in windows(words.get_ids(), first, last) {
            let vector = unit(&self.first_token(&window).map_err(|error| EngineError::runtime(error.to_string()))?)?;
            total.resize(vector.len(), 0.0);
            total.iter_mut().zip(vector).for_each(|(sum, value)| *sum += weight as f64 * value);
        }
        unit(&total)
    }

    /// BGE Small uses the first token of the last hidden layer.
    fn first_token(&self, ids: &[u32]) -> candle_core::Result<Vec<f64>> {
        let ids = Tensor::new(ids, &Device::Cpu)?.unsqueeze(0)?;
        let hidden = self.model.forward(&ids, &ids.zeros_like()?, None)?;
        Ok(hidden.get(0)?.get(0)?.to_vec1::<f32>()?.into_iter().map(f64::from).collect())
    }
}

/// `_bge_windows`: up to 480 tokens each, between the two that BERT expects, and their weight.
fn windows(ids: &[u32], first: u32, last: u32) -> Vec<(Vec<u32>, usize)> {
    let mut chunks: Vec<&[u32]> = ids.chunks(WINDOW).collect();
    if chunks.is_empty() {
        chunks.push(&[]);
    }
    let framed = |chunk: &[u32]| [&[first], chunk, &[last]].concat();
    chunks.into_iter().map(|chunk| (framed(chunk), chunk.len().max(1))).collect()
}

fn unit(values: &[f64]) -> Result<Vec<f64>> {
    let norm = values.iter().map(|value| value * value).sum::<f64>().sqrt();
    if norm == 0.0 || !norm.is_finite() {
        return Err(EngineError::value("invalid embedding norm"));
    }
    Ok(values.iter().map(|value| value / norm).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_read_in_windows() {
        let sizes = |count: u32| {
            let ids: Vec<u32> = (0..count).collect();
            windows(&ids, 101, 102).iter().map(|(ids, weight)| (ids.len(), *weight)).collect::<Vec<_>>()
        };
        assert_eq!(sizes(0), [(2, 1)]);
        assert_eq!(sizes(480), [(482, 480)]);
        assert_eq!(sizes(1000), [(482, 480), (482, 480), (42, 40)]);
    }

    #[test]
    fn an_empty_vector_is_refused() {
        assert_eq!(unit(&[3.0, 4.0]).unwrap(), [0.6, 0.8]);
        assert_eq!(unit(&[0.0]).unwrap_err().message, "invalid embedding norm");
        assert!(unit(&[f64::NAN]).is_err());
    }
}
