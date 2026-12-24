//! Which model files suit this PC. Windows only: the Mac engine has one fixed set.

use std::path::{Path, PathBuf};

use cv_core::pytext;

/// The setting `visionModel`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VisionModel {
    Qwen25Vl7b,
    #[default]
    Qwen35_9b,
}

impl VisionModel {
    pub fn setting(self) -> &'static str {
        match self {
            Self::Qwen25Vl7b => "qwen2.5-vl-7b",
            Self::Qwen35_9b => "qwen3.5-9b",
        }
    }

    pub fn parse(setting: &str) -> Option<Self> {
        [Self::Qwen25Vl7b, Self::Qwen35_9b].into_iter().find(|model| model.setting() == setting)
    }
}

/// Memory is in bytes. `total` is 0 without a graphics card that can run the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    pub gpu: String,
    pub total: u64,
    pub free: u64,
}

impl Hardware {
    /// The card with the most memory of its own.
    #[cfg(windows)]
    pub fn detect() -> Self {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
            DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory1,
        };
        use windows::core::Interface;
        let mut best = Self::default();
        // SAFETY: DXGI is asked for facts only, and every pointer is to a local value.
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return best };
            for i in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(i) else { break };
                let Ok(about) = adapter.GetDesc1() else { continue };
                let total = about.DedicatedVideoMemory as u64;
                if about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || total <= best.total {
                    continue;
                }
                let mut memory = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                let asked = adapter
                    .cast::<IDXGIAdapter3>()
                    .and_then(|adapter| adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut memory));
                let free = asked.map_or(total, |()| memory.Budget.saturating_sub(memory.CurrentUsage));
                let name = String::from_utf16_lossy(&about.Description);
                best = Self { gpu: name.trim_end_matches('\0').trim().into(), total, free };
            }
        }
        best
    }

    #[cfg(not(windows))]
    pub fn detect() -> Self {
        Self::default()
    }
}

/// How to run the chosen vision model. llama.cpp itself decides how many layers fit on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelPlan {
    pub model: VisionModel,
    /// Read the pictures on the processor, which leaves the card's memory to the language part.
    pub projector_on_cpu: bool,
    pub context: u32,
    /// Speech and pictures do not fit on the card together.
    pub one_at_a_time: bool,
    /// What to tell a person whose card is small. The model never changes without them.
    pub notice: String,
}

const GB: u64 = 1_000_000_000;

pub fn choose_files(model: VisionModel, hardware: &Hardware) -> ModelPlan {
    // Cards sold as 8 GB report a little less.
    let (needed, comfortable) = match model {
        VisionModel::Qwen25Vl7b => (7 * GB, "8 GB"),
        VisionModel::Qwen35_9b => (9 * GB, "10 GB"),
    };
    let lighter = "Qwen2.5-VL 7B needs less memory and can be chosen in Settings.";
    let notice = if hardware.total >= needed {
        String::new()
    } else {
        let card = if hardware.total == 0 {
            "No graphics card with its own memory was found, so describing a clip can take many minutes.".into()
        } else {
            let size = pytext::float(pytext::round(hardware.total as f64 / (1u64 << 30) as f64, 1));
            format!(
                "This graphics card has {size} GB of memory. The video model works best with {comfortable} or more, so indexing will be slower."
            )
        };
        if model == VisionModel::Qwen35_9b { format!("{card} {lighter}") } else { card }
    };
    ModelPlan {
        model,
        projector_on_cpu: hardware.total < 7 * GB,
        context: 4096,
        one_at_a_time: hardware.total < 11 * GB,
        notice,
    }
}

/// Where a bundled program is: beside the engine or in its own folder there, then on PATH.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    // llama.cpp and whisper.cpp carry different versions of the same libraries, so each has a folder.
    let beside = std::env::current_exe().ok().and_then(|engine| Some(engine.parent()?.to_path_buf()));
    let beside = beside.into_iter().flat_map(|here| [here.clone(), here.join(name)]);
    let search = std::env::var_os("PATH").unwrap_or_default();
    // An app started from the Finder doesn't see Homebrew's folders.
    let usual: &[&str] = if cfg!(windows) { &[] } else { &["/opt/homebrew/bin", "/usr/local/bin"] };
    let folders = beside.chain(std::env::split_paths(&search)).chain(usual.iter().map(PathBuf::from));
    folders.map(|folder| folder.join(&file)).find(|path| path.is_absolute() && is_program(path))
}

#[cfg(unix)]
pub(crate) fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn is_program(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_card_is_told_and_never_given_another_model() {
        let card = |size: u64| Hardware { gpu: "Card".into(), total: size << 30, free: size << 30 };
        for model in [VisionModel::Qwen25Vl7b, VisionModel::Qwen35_9b] {
            for size in [0, 4, 6, 8, 12, 24] {
                let plan = choose_files(model, &card(size));
                assert_eq!(plan.model, model);
                assert_eq!(plan.projector_on_cpu, size < 8);
                let enough = if model == VisionModel::Qwen35_9b { 10 } else { 8 };
                assert_eq!(plan.notice.is_empty(), size >= enough, "{size} GB");
            }
        }
        let said = choose_files(VisionModel::Qwen35_9b, &card(8)).notice;
        assert!(said.contains("8.0 GB") && said.contains("Qwen2.5-VL 7B"), "{said}");
    }

    #[test]
    fn settings_read_back() {
        for model in [VisionModel::Qwen25Vl7b, VisionModel::Qwen35_9b] {
            assert_eq!(VisionModel::parse(model.setting()), Some(model));
        }
        assert_eq!(VisionModel::parse("something else"), None);
    }
}
