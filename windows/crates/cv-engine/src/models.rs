//! Which model files suit this PC. Windows only: the Mac engine has one fixed set.

use std::path::PathBuf;

/// The setting `visionModel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisionModel {
    Qwen25Vl7b,
    Qwen35_9b,
}

/// Memory is in bytes. `total` is 0 without a graphics card that can run the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    pub gpu: String,
    pub total: u64,
    pub free: u64,
}

impl Hardware {
    pub fn detect() -> Self {
        todo!()
    }
}

/// Files to load, by their keys in `downloads`, and how to run them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelPlan {
    pub model: String,
    pub projector: String,
    /// Layers on the graphics card. The rest runs on the processor.
    pub gpu_layers: u32,
    pub context: u32,
}

pub fn choose_files(model: VisionModel, hardware: &Hardware) -> ModelPlan {
    todo!()
}

/// Where a bundled program or model is: beside the engine, or in the data folder.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    todo!()
}
