# ClipVault for Windows: models and engine port

Checked 2026-12-23 against `main` at 85c22a8. Three kinds of statement are kept apart:
**measured** (run on this Mac), **read** (source or official page), **estimate** (arithmetic).
Nothing has run on Windows or on an NVIDIA/AMD/Intel card.

## 1. Decisions

| Topic | Decision |
| --- | --- |
| Vision runtime | llama.cpp v1.2.0 (nightly b13368), `llama-server.exe`, separate process, Vulkan with CPU fallback |
| Vision model | Setting `visionModel`: `qwen2.5-vl-7b` or `qwen3.5-9b`. Both run through the same server and code. Default: Qwen3.5-9B (section 8) |
| Speech | whisper.cpp 1.9.6, separate process, Vulkan with CPU fallback, large-v3-turbo |
| Search vectors | Official BGE-small safetensors in-process on the CPU: `candle-*` 0.11.1, `tokenizers` =0.23.2 |
| Laya, GLiClass | Leave out of v1. Keep the provider trait, table columns and `taxonomyShadowUnavailable` event |
| OCR, media | Tesseract and FFmpeg stay bundled programs, called as today |
| Engine | One Rust library plus a `clipvault-engine.exe` JSONL program. Same DB schema 5, protocol 1 |
| Image code | Own ports of Pillow and OpenCV operations (proved, section 4). No OpenCV, no `image` resize |
| Toolchain | Rust 1.100.1. candle-core 0.11.1 does **not** compile for x86-64 on Rust 1.90.0 (measured) |

## 2. What the models are asked (read, plus the benchmark logs)

- Frames: 2 per second, 512 px wide (512x288 for 16:9), JPEG q2. Six frames (3 s) per request, 320 output
  tokens, temperature 0. On bad JSON, one text-only repair request. So a 30 s clip is 10 requests.
- Game check: up to 3 requests of up to 3 frames. HUD pass: frames at 1920 px, no model.
- Image tokens per 512x288 frame: Qwen2.5-VL 180 (504x280), Qwen3.5 144. Six frames: 1,080 and 864.
- Whole prompt, measured on MLX over 143 items: Qwen2.5-VL 1,402-1,413 tokens, Qwen3.5 1,092-1,199.
  Output median 180/197, max 320. A 4,096 context is enough, with room for the repair.
- Whisper: each track as 16 kHz mono WAV, English, no conditioning on earlier text, word times.
- BGE-small: 480-token windows plus CLS/SEP, first-token vector, unit length, weighted by window size, 384 values.

## 3. Part A: models

### 3.1 Vision runtime

Start one hidden process per loaded model:

```
llama-server.exe -m <model> --mmproj <mmproj> --host 127.0.0.1 --port <free> --api-key-file <file>
  --offline -c 4096 -np 1 -cram 0 -fit on -fitt 1024 --reasoning off --no-slots --log-disable
```

- Request: `/v1/chat/completions`, six base64 `image_url` parts then the prompt, `temperature 0`, `max_tokens 320`,
  `cache_prompt false` (the README says prompt caching can change results). No JSON grammar in v1, so the
  tolerant parser and repair behave as on the Mac. `--reasoning off` is essential for Qwen3.5.
- Leave `--image-min-tokens` unset. llama.cpp warns that Qwen wants 1,024 tokens per image, but that is for
  pointing at coordinates, which ClipVault never asks for, and it would raise image tokens 6-7 times.
- Put the process in a Windows Job Object (`KILL_ON_JOB_CLOSE`), below-normal priority, `CREATE_NO_WINDOW`.
  Random key per start. Health check, one restart, then a clear "graphics driver" error.
- Why a separate process: a driver reset or out-of-memory error then costs one request, not the app, and freeing
  graphics memory before a game is just ending the process.
- Vulkan source contains the operators Qwen3.5 needs, including `GATED_DELTA_NET` and `SSM_CONV` (read). Correct
  output on real cards is unverified.

**Building it (measured).** Homebrew's source for llama.cpp v1.2.0 and whisper.cpp 1.9.6 cross-compiled and linked on
this Mac with mingw-w64 14, shaderc and the Vulkan headers. That gives `llama-server.exe`, `whisper-cli.exe`,
`whisper-server.exe`, `ggml-vulkan.dll` and 14 CPU variants, so **no prebuilt third-party program is needed**. Notes:
- `GGML_BACKEND_DL=ON`: only `ggml-vulkan.dll` imports `vulkan-1.dll`, so a PC without Vulkan should still start on the CPU.
- Linking fails with `-static` ("multiple definition of `_Unwind_Resume`"). Ship `libstdc++-6.dll`,
  `libgcc_s_seh-1.dll` and `libwinpthread-1.dll` beside the programs.
- `libvulkan-1.a` is generated from the headers with `dlltool`. No Vulkan SDK needed.
- The two projects carry different ggml builds. Keep them in separate folders.

Alternatives:

| Option | Why not |
| --- | --- |
| `llama-cpp-2` 0.1.161 in-process | Works in principle, but a driver crash ends the app, and C++ enters the main build |
| CUDA build | NVIDIA only, about 230 MB plus 426 MB of runtime against about 17 MB for the Vulkan DLL. Possible later add-on |
| ONNX Runtime + DirectML | `ort` is still 2.0.0-rc.15. Microsoft describes DirectML as "in sustained engineering". No matching export of either model was found |
| candle, mistral.rs | No Vulkan or DirectML, so no AMD or Intel graphics |
| Ollama, LM Studio | A second app to install, with its own updates, and it hides quantisation |

### 3.2 Files

SHA-256 and sizes come from Hugging Face's file records. HEAD requests confirmed size, hash and `Accept-Ranges: bytes`
for the first and third file.

| Use | Repository, licence | File | Bytes | SHA-256 |
| --- | --- | --- | --- | --- |
| Qwen2.5-VL | `ggml-org/Qwen2.5-VL-7B-Instruct-GGUF`@508edd0a, Apache-2.0 | `Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf` | 4,683,072,032 | 9258bf05b12686d097ff3b6b18d968ab393649780aa2b3cd67fec43d50554392 |
| | | `mmproj-Qwen2.5-VL-7B-Instruct-Q8_0.gguf` | 853,119,712 | 2ddb555391bae966e412deab9e07b58afa18bcc06930ba0f1c78a3695ab9e506 |
| Qwen3.5 | `unsloth/Qwen3.5-9B-GGUF`@3885219b, Apache-2.0 | `Qwen3.5-9B-Q4_K_M.gguf` | 5,680,522,464 | 03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8 |
| | | `Qwen3.5-9B-Q4_K_S.gguf` | 5,394,097,376 | 023713a5240bf58a84d2890a30deb2e0485abb5b9b9c33ba67596e9248b35f80 |
| | | `Qwen3.5-9B-IQ4_XS.gguf` | 5,168,653,536 | 7e918aeca06c52bcb528ea6b04b4ec957e75ee8c0a73138854c0dfcf371ea429 |
| | | `Qwen3.5-9B-Q3_K_M.gguf` | 4,673,643,744 | 8fed90306e4f019e2bf35f3766470b7bc59ea1a9dae00f5ceb20b43cb5514393 |
| | | `mmproj-F16.gguf` | 918,166,080 | f70dc3509053962b0d0d3ee8a7eacebf5d60aa560cad78254ae8698516ae029f |
| 6 GB, 2.5-VL | `bartowski/Qwen_Qwen2.5-VL-7B-Instruct-GGUF`, Apache-2.0 | `Qwen_Qwen2.5-VL-7B-Instruct-IQ4_XS.gguf` | 4,218,471,232 | 8ac20486d10233a92fc6d1dff00a357d0baca47137a72550db9e87d0a2cd1fae |
| | | `Qwen_Qwen2.5-VL-7B-Instruct-Q3_K_M.gguf` | 3,808,389,952 | b45973198cd3867775e994338f19fe19b14a0f26a9e66e6e30582031700059ef |
| Small PC | `ggml-org/Qwen3.5-4B-GGUF`, Apache-2.0 | `Qwen3.5-4B-Q4_K_M.gguf` | 3,032,091,584 | 217002fa8008ef4fc6d548353a3aebef055a96e6ff8e0e2c0953ef8254a89c14 |
| | | `mmproj-Qwen3.5-4B-Q8_0.gguf` | 366,894,560 | 5a5ba634d46f9888599963bfc52194eadf099e1efdbee46d71957d911cf62654 |
| Speech | `ggerganov/whisper.cpp`, MIT | `ggml-large-v3-turbo.bin` | 1,624,555,275 | 1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69 |
| | | `ggml-large-v3-turbo-q8_0.bin` | 874,188,075 | 317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1 |
| Search | `BAAI/bge-small-en-v1.5`, MIT | `model.safetensors` | 133,466,304 | 3c9f31665447c8911517620762200d2245a2518d6e7208acc78cd9db317e21ad |

- Qwen2.5-VL: ggml-org is the llama.cpp project itself and its docs list this repository.
- Qwen3.5-9B: Qwen publishes no GGUF, and ggml-org has only other sizes. unsloth's is the most downloaded
  (about 4.1 million). `bartowski/Qwen_Qwen3.5-9B-GGUF` is the second source.
- Use the F16 vision part, not BF16: older cards lack BF16 in Vulkan.
- Do not use Qwen2.5-VL-**3B**: its licence is `qwen-research`, not Apache.

### 3.3 Memory (estimates, in GiB)

Total = weights + vision part + context memory + working buffers. Context at 4,096 tokens: Qwen2.5-VL 0.22 (28 layers x 4 heads
x 128), Qwen3.5 0.13 (only 8 of 32 layers keep one) plus a small recurrent state. Working buffers assumed 0.5. Windows and other
apps usually hold 0.5-1.

| Setup | Weights | Vision | Total | 8 GB card | 6 GB card |
| --- | --- | --- | --- | --- | --- |
| Qwen2.5-VL Q4_K_M | 4.36 | 0.79 | **5.9** | Fits | Partly on CPU |
| Qwen2.5-VL IQ4_XS | 3.93 | 0.79 | 5.4 | Fits | Fits with the vision part on the CPU (about 4.7) |
| Qwen2.5-VL Q3_K_M | 3.55 | 0.79 | 5.1 | Fits | Borderline |
| Qwen3.5-9B Q4_K_M | 5.29 | 0.86 | **6.8** | Tight | No |
| Qwen3.5-9B Q4_K_S | 5.02 | 0.86 | 6.5 | Fits if little else is open | No |
| Qwen3.5-9B IQ4_XS | 4.81 | 0.86 | 6.3 | Fits | No |
| Qwen3.5-9B Q3_K_M | 4.35 | 0.86 | 5.8 | Fits | Partly on CPU |
| Qwen3.5-4B Q4_K_M | 2.82 | 0.34 | 3.8 | Fits | Fits |

For comparison, MLX peaked at 6.64 GB (2.5-VL) and 7.26 GB (3.5-9B) here (measured).

Choice by free graphics memory, read from DXGI (`QueryVideoMemoryInfo`) when the model is chosen:
- **8 GB or more:** Q4_K_M for Qwen2.5-VL. For Qwen3.5-9B, Q4_K_S on 8 GB and Q4_K_M from 10 GB.
- **6 GB:** Qwen2.5-VL IQ4_XS with `--no-mmproj-offload`. Qwen3.5-9B Q3_K_M needs part of it on the CPU, which `-fit` arranges.
- **Under 6 GB, or no usable Vulkan:** the CPU path works in principle but could take minutes per clip. Say so and let the person
  choose: index without visual descriptions, or run slowly overnight. Qwen3.5-4B is the likely better answer, but
  nobody has benchmarked it on ClipVault's prompts, so it must not be a silent substitute.
- 16 GB of system memory rules out holding two copies. Run one model at a time: end vision before speech unless
  free memory covers both. Count the reload time on a real PC. If it matters, queue all vision, then all speech.

### 3.4 Speech

- `whisper-cli.exe -m <model> -l en -mc 0 -bs 1 -bo 5 -ojf`, one process per track. Use the full 1.62 GB model on 8 GB cards and q8_0 below that.
- mlx_whisper uses greedy decoding with a temperature fallback, hence beam 1. whisper.cpp's word times come from token times
  (or `-dtw large.v3.turbo`), so **word times and some words will differ** from the Mac.
- Keep the engine's filters for noise and repeated text, and apply them to whisper.cpp's `no_speech_prob` and
  token probabilities. Recheck the thresholds with the parity set.
- Rejected: `whisper-rs` 0.16.0 (in-process, same crash risk, needs Vulkan libraries at link time),
  candle whisper (no AMD), Windows speech recognition (different results, different engine).

### 3.5 Search vectors

Measured with the BERT model already on this Mac (all-MiniLM-L6-v2, same architecture and pooling path as BGE), 44 texts, empty to 900 words:

| Compared | Largest difference in one value | Lowest cosine | Largest change in any pair's score |
| --- | --- | --- | --- |
| Rust (candle, CPU) and PyTorch | 0.0000003 | 1.000000 | 0.0000006 |
| Rust (candle, CPU) and the Mac's MLX on the GPU | 0.00135 | 0.999996 | 0.0022 |
| MLX on the CPU and PyTorch | 0.0000002 | - | - |

Token lists were identical for all 44. The remaining gap is MLX's own GPU rounding, not the port. `storage.embeddings()`
mixes all stored vectors without checking the model, so Windows **must** use these same weights. Then a moved library keeps
working. A score within 0.002 of a cut-off (.66, .60, .56) can still fall on the other side. BGE itself was not run.
candle took 60-110 ms per text here, which is fine for one query. No graphics memory is used.

### 3.6 The two tag models

They run only as a shadow comparison and never change tags. Laya needs MLX. GLiClass needs PyTorch. The project's own
calibration kept keyword tags active (precision .95, recall .76, against 1.00/.12 or .70/.28 for the best councils).
Leaving them out changes nothing a user sees. The shadow list is empty and model status omits both rows.

### 3.7 Downloads in the app

1. A versioned manifest compiled into the program: key, repository, commit, file, bytes, SHA-256, licence, licence link.
2. Consent page before any connection: what each file is for, size, source, licence, target folder, free space. Nothing is
   preselected beyond the default set. "Not now" leaves browsing, playback and keyword search working.
3. Space check: remaining bytes + max(2 GB, 10%), on the drive that holds the data folder. Same rule as today.
4. `ureq` 3.6.0 from `https://huggingface.co/<repo>/resolve/<commit>/<file>`, no account and no identifying headers. Write
   `<file>.partial` plus a small JSON with the ETag. Resume with `Range` and `If-Range`. A 200 answer means start again.
5. Three tries, waiting 1, 2 and 4 s. Cancel keeps the partial file. SHA-256 of the whole file before an atomic rename.
   A mismatch deletes only that partial file.
6. Same events: planned, downloading, fileProgress, retrying, failed, modelComplete, complete.
7. Afterwards no network use. `llama-server --offline`, loopback only. `CLIPVAULT_OFFLINE=1` blocks downloads.
   Files live in `<data>\models\files\<repo>\<commit>\`, not in the Hugging Face cache layout, which needs links.
8. "Use a file I already have" checks the hash and copies it, for slow connections.

### 3.8 Needed for a real parity test on this Mac

The two Q4_K_M models and their vision parts, `ggml-large-v3-turbo.bin`, and BGE `model.safetensors` with `config.json` and
`tokenizer.json`: **13,892,901,867 bytes** for the six large files. Homebrew's llama.cpp and whisper.cpp then run the comparison on Metal.
Pass marks: valid JSON at least as often as MLX (143/143), and game answers and event scores within the spread
between two MLX quantisations. Compare against the benchmark's answers, not text for text.

## 4. Spike results

The spike code is now `crates/cv-vision` (`pillow.rs`, `sift.rs`, `npz.rs`) and `cv_core::pytext`.
Inputs: generated images from 37x29 to 2560x1440, plus local benchmark frames that exclude the holdout. References: Pillow 12.3.0, OpenCV 5.0.0, Python 3.14.6.

| Operation | Cases | Values | Largest difference | Values that differ |
| --- | --- | --- | --- | --- |
| Resize: bilinear, bicubic, Lanczos; gray and colour | 288 | about 356 million | **0** | 0 |
| Colour to gray | 20 | 36 million | 0 | 0 |
| Crop, including outside the edge | 40 | 74 million | 0 | 0 |
| Gaussian blur | 60 | 5.2 million | 0 | 0 |
| Rotate, slant (bicubic) | 160 | 73 million | **1 of 255** | 4, generated images only |
| Resize of float images | 4 | 512 | 0.00000006 | 3 |
| JPEG decode: `zune-jpeg` 0.5.19 and `turbojpeg` 1.6.0 | 108 each | 356 million each | 0 | 0 |
| `SequenceMatcher.ratio` | 20,460 pairs | - | 0 | 0 |

So use `zune-jpeg`, which is pure Rust.

**OpenCV matching** (SIFT, two-nearest matching, ratio test, RANSAC), on 300 minimap crops:

| | Result |
| --- | --- |
| Same final map answer | **300 of 300** (244 named a map, 56 correctly stayed empty) |
| Keypoints | 282,575 in OpenCV, 282,543 in Rust. 282,491 paired |
| Descriptors that differ | 3,764 of the paired (1.3%). Largest difference 61 of 255 on Valorant frames, 8 on others |
| Paired keypoints | Up to 0.048 px and 0.98 degrees apart. Pairs were only accepted under 0.05 px and 1 degree |

It is not bit-identical. The answer is what must match, so the test asserts the answer and a cell count within 1.
What went wrong on the way, and is worth keeping as tests:
- Python's default is `enable_precise_upscale=False`. With the other setting the Rust port lost 7 of 282 answers.
- Without fused multiply-add, 1 of 282 Valorant answers changed (an empty answer became a map, at 13 cells against
  a limit of 12). The x86 build under Rosetta gave the same map answers as ARM in both modes, with at most 2 more differing descriptors.
- So use `f32::mul_add` everywhere, with `#[target_feature(enable = "avx2,fma")]` versions picked at run time. Old CPUs
  use software fusing: same answer, about 8 times slower here (245 ms against about 30 ms per crop).
- One 372x342 crop takes about 58 ms in Rust (detect and match) and 30 ms in Python with threads. It is single-threaded and unoptimised.

Both spikes also linked as Windows executables. They were not run.

## 5. Part B: the port

### 5.1 Layout

```
windows/
  Cargo.toml  rust-toolchain.toml (1.100.1)
  crates/cv-core     shared types, errors, Python-compatible JSON and text   (frozen first)
  crates/cv-vision   pixels: package 1
  crates/cv-rules    text and event rules: package 2
  crates/cv-library  database, files, search: package 3
  crates/cv-engine   models, pipeline, server, CLI, Windows: package 4
  crates/cv-app      the interface (separate plan)
  parity/            golden generator (Python), runner, public goldens
  native/            build scripts for llama.cpp, whisper.cpp, FFmpeg, Tesseract
```

Shared resources (`places.json`, `*.npz`, `game_profiles_v1.json`, `map_context.json`) are read from `src/clipvault` with
`include_bytes!`, so there is one copy.

### 5.2 Crates

| Need | Choice |
| --- | --- |
| SQLite | `rusqlite` 0.44.0, `bundled` (Python here uses SQLite 3.55.0). Confirm FTS5 and equal `bm25` order in a test |
| JSON | `serde_json` with `preserve_order`, plus `cv_core::pyjson` for text that is stored or hashed |
| Regex | `regex` by default. `fancy-regex` 0.22.0 only for the lookaround patterns, in 9 modules |
| Unicode | `unicode-normalization` 0.1.26, `icu_casemap` 2.4.0 for casefold, `unicode-general-category`. Python uses Unicode 16.0 |
| Similarity | Own `ratio` from the spike. It includes the 200-character rule |
| NPZ | Own 45-line reader over `zip` and `half` (float16 and text arrays). `ndarray-npy` does not cover the text arrays |
| Images | Own `pillow` and `sift` modules. `zune-jpeg` to read, a 60-line TIFF writer for Tesseract |
| Hash, HTTP | `sha2` 0.11.3, `ureq` 3.6.0 |
| Dates | `jiff` or `chrono` with local time zone. English month names must not follow the PC's language |
| Windows | `windows` 0.101.0 |

File watching: keep the 5 s poll and 30 s "still being written" rule. `notify` 9.0.1 may wake the poll early later, but
it misses events on network drives, so it cannot replace it.

### 5.3 Module map

Parity: **B** bit-exact, **N** numeric limit, **E** equal output (text or JSON), **S** same behaviour, platform-specific code.

| Python | Lines | Rust | Parity | Traps |
| --- | --- | --- | --- | --- |
| domain, `__init__` | 80 | cv-core | E | Job state names |
| minimap | 62 | cv-vision::minimap, sift | N | Section 4. Tie goes to the lowest index |
| pixelfont | 73 | cv-vision::pixelfont | N 1e-5 | Float resize, correlation, `argmax` picks the first of equals |
| games: layout vote | 229 | cv-vision::layout | N 1e-5 | float16 weights, blank limit .03, at least 9 frames |
| games: names | | cv-rules::games | E | Alias table, `title()` after apostrophes |
| ocr | 106 | cv-vision::ocr | E | Same Tesseract version **and** `eng.traineddata`. Form feed split. `;` in PATH. No console window |
| screen: observe | 534 | cv-vision::screen | B masks | Point thresholds straight after resize |
| screen: interpret | | cv-rules::screen | E | Majority ties follow first appearance |
| player_events: pixels | 728 | cv-vision::feeds | B masks | Lanczos x3/x4, rotate -6, blur 14, slant |
| player_events: text | | cv-rules::feeds | E | Similarity limits .5-.85, argument order matters |
| hud: collect | 699 | cv-vision::hud | E | 24 frames in flight. Results in frame order |
| hud: analyze and after | | cv-rules::hud | E | Rounding half to even, dict order, `pack`/`unpack` |
| places | 301 | cv-rules::places | E | NFKD and casefold |
| titles, synthesis, taxonomy | 1,208 | cv-rules | E | Title width, `f"{x:g}"`, definition hash |
| organize: rules, details | 260 | cv-rules | E | Number formats |
| organize: generate | | cv-library::organize | E | `casefold` name clashes, colour order |
| storage | 775 | cv-library::storage | E | Same schema text and steps, one transaction each, WAL, stable sorts, `<f4` vectors |
| fingerprint | 22 | cv-library | B | First and last MiB, version text |
| discovery, monitoring | 249 | cv-library | S | Case-insensitive paths, long paths, files locked while recording |
| recorders, recording | 532 | cv-library::recorders | E | Section 5.5, lookbehind, invisible marks, local time |
| filters, search | 383 | cv-library::search | E, scores 1e-9 | bm25, exact order of additions |
| activity, logbook | 688 | cv-library | E | Path hiding must learn `C:\`, `\\server\`, `\\?\` and `/`. **Privacy-critical** |
| media | 181 | cv-engine::media | S | D3D11 decoding or dav1d in place of VideoToolbox. "This Mac" texts |
| providers | 428 | cv-engine::providers | E parser, S models | Tolerant JSON parser and repair |
| model_downloads | 279 | cv-engine::downloads | S | Section 3.7 |
| decision_providers | 271 | not ported | - | Section 3.6 |
| pipeline | 600 | cv-engine::pipeline | E | Checkpoint hashes need Python's JSON text |
| server, cli | 979 | cv-engine | E | Below |

Python details needing `cv-core` helpers with their own goldens: `json.dumps` (`", "` separators, ASCII escapes, `1e-05`, `1e+16`, `1.0`),
`round` half to even, `%g`, `str.split()` on Unicode spaces, `casefold`, `title`, `capitalize`, `Counter.most_common` ties.

### 5.4 Contract and data

- Same 44 method names, 8 event names, field names and order. Errors keep Python's class names as `code` (`ValueError`, `KeyError`, `FileNotFoundError`...).
  `KeyError` messages keep their quotes. One addition: `getSystemStatus` returns the same keys. `python` is empty and
  `packages` holds the Windows runtimes.
- New providers get honest identities, for example `("llama.cpp", "ggml-org/Qwen2.5-VL-7B-Instruct-GGUF", "generation-v2-text-repair-max-320+b13368", "Q4_K_M")`.
  Finished clips from a Mac stay finished. Only a clip analysed again gets new model results. BGE keeps its model name and window version.
- Data folder: `CLIPVAULT_DATA_DIR`, else `%LOCALAPPDATA%\Clipvault` (known folder `LocalAppData`, never Roaming). Same names inside.
- Moving a library: stored paths are absolute. A scan already finds a clip again by fingerprint and updates its path, so folders,
  favourites and titles survive. Only a scan of the new clip folder is needed. Never open the same library from two computers or over a network drive (WAL).
- Paths: `dunce`-style paths without `\\?\` for storage and display, extended form only for file calls. `path.resolve()` on
  Windows follows mapped drives differently, so test drive letters, UNC and OneDrive.
- Game running: `SHQueryUserNotificationState` (`QUNS_RUNNING_D3D_FULL_SCREEN`), then the foreground window covering its
  monitor while its process is a known game or not a known browser or player. This belongs to the app, which sends the existing `setGameActivity`. On start, stop the model process at once to free graphics memory.

### 5.5 Recorder folders on Windows

Find the base with the Videos known folder (`FOLDERID_Videos`). It may be translated, moved or in OneDrive, so never build it from the user name.

| Recorder | Default to offer |
| --- | --- |
| SteelSeries Moments | `Videos\SteelSeries Moments` |
| NVIDIA App, ShadowPlay | `Videos\NVIDIA\<Game>` |
| AMD Adrenalin | `Videos\Radeon ReLive\<Game>` |
| Xbox Game Bar | `Videos\Captures` |
| Outplayed | `Videos\Overwolf\Outplayed\<Game>` |
| Insights Capture | `Videos\Insights Capture` |
| Discord Clips | `Videos\Discord Clips` |
| OBS Studio | `Videos` itself (`Movies` on a Mac). Do not add by default, too broad |
| Medal | `Medal\Clips\<Game>`, usually at a drive root. Check each fixed drive |
| Steam, PlayStation 5, Bandicam | No fixed folder. The person picks it. PS5 exports sit in `CREATE\Video Clips` on the USB drive |

At first start, list only folders that exist and hold a supported video, unticked. The patterns are already lower case with `/`, so
normalise `\` to `/` and drop the drive and `Users\<name>` before matching. "Getting clips onto the Mac" and the AV1 notes need Windows text. These
defaults come from `docs/RECORDERS.md`. Only SteelSeries was ever checked with a real clip.

### 5.6 Parity harness

`parity/generate.py` imports the Python engine and writes cases. `cargo test -p parity` replays them.

1. **Public goldens, in git.** Invented text and generated pictures only: the inputs of the existing 290 tests (the
   game context, event accuracy, recorder, title, activity and organize tests are mostly tables already), Python-JSON and Unicode cases, database schema dump, one JSONL session with the fake providers, resize/slant/blur/rotate hashes.
2. **Private goldens, never in git.** Written to the folder in `CLIPVAULT_PARITY_DIR`. The generator refuses a folder inside a git
   work tree. Holds frames, masks, OCR text and names. Failures print a case number and size of the difference, never text, names or paths.
3. **Whole-library replay.** Stored HUD artifacts keep every OCR line and signal (`hud.pack`). From the read-only backup, `unpack` then
   `analyze`, `corroborate`, `describe`, `clip_title`, `rules` compares all event and title rules on every real clip without any video. Exclude the holdout.
4. **Database, both ways.** Rust opens a Python-made fixture and Python opens a Rust-made one. Compare schema, listings, search results and order, `PRAGMA integrity_check`.
5. **End to end.** Fake providers, generated video, import, search, playback, through JSONL on both engines. Ignore times and run ids.

Functions with goldens: every `pillow::*`, `minimap::match_map`, `pixelfont::read`, `layout::visual_vote`, `screen::observe`, each feed reader,
`hud::{classify, analyze, corroborate, describe}`, `screen::interpret`, `places::read`, `clip_title`, taxonomy `classify`, `rules`, `recorders::identify`, `filtered`, `search`, `redact`, `pyjson::dumps`, provider JSON parser, all JSONL answers.

FFmpeg frames themselves may differ slightly between ARM and x86 scaling code, and Tesseract may read a doubtful letter differently.
Parity is therefore tested from saved frames and saved OCR text, stage by stage. Only a Windows PC can show the combined effect.

## 6. Four work packages

First, one short shared step: commit `cv-core` and the signatures below with `todo!()` bodies. After that each package edits only its own crate
and its own `parity/<crate>/` folder. `cv-vision` calls `cv-rules` only through the listed functions.

### Shared: `cv-core` (frozen)

```rust
pub type Json = serde_json::Value;                 // preserve_order
pub type Object = serde_json::Map<String, Json>;
pub struct EngineError { pub code: &'static str, pub message: String }   // code = Python class name
pub type Result<T> = std::result::Result<T, EngineError>;
pub struct ProviderIdentity { pub provider: String, pub model_id: String, pub model_revision: String, pub quantization: String }
pub struct ClipEvidence { pub game: String, pub scene: String, pub action: String, pub characters: Vec<String>, pub locations: Vec<String>,
    pub onscreen_text: Vec<String>, pub notable: Vec<String>, pub tags: Vec<String>, pub raw: String }
pub struct Transcript { pub text: String, pub language: String, pub segments: Vec<Json> }
pub struct ProbeResult { pub duration: f64, pub audio_streams: usize, pub recording: Object }
pub enum JobState { /* same strings as domain.py */ }
/// One half-second HUD sample. Keys as in hud.py: time, text, and signals.
pub struct Sample { pub time: f64, pub text: Vec<String>, pub signals: Object }
pub trait Cancel: Sync { fn check(&self) -> Result<()>; }
pub trait VisionProvider: Send + Sync { fn identity(&self) -> ProviderIdentity;
    fn analyze(&self, images: &[PathBuf], prompt: &str) -> Result<ClipEvidence>; fn load(&self) -> Result<()>; fn unload(&self); fn is_loaded(&self) -> bool; }
pub trait TranscriptionProvider: Send + Sync { fn identity(&self) -> ProviderIdentity;
    fn transcribe(&self, wav: &Path, language: &str) -> Result<Transcript>; fn load(&self) -> Result<()>; fn unload(&self); fn is_loaded(&self) -> bool; }
pub trait EmbeddingProvider: Send + Sync { fn identity(&self) -> ProviderIdentity;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f64>>>; fn load(&self) -> Result<()>; fn unload(&self); fn is_loaded(&self) -> bool; }
pub mod pyjson { pub fn dumps(v: &Json, sort_keys: bool, compact: bool, ascii: bool) -> String; }
pub mod pytext { pub fn casefold(s: &str) -> String; pub fn title(s: &str) -> String; pub fn round(v: f64, digits: i32) -> f64;
    pub fn general(v: f64) -> String; pub fn ratio(a: &str, b: &str) -> f64; }
```

### Package 1: `cv-vision` (pixels, OCR)

Moves the spike in, then ports pixelfont, layouts, OCR scheduling, screen and feed readers, HUD collection. Done when masks are bit-exact and map answers all match.

```rust
pub mod pillow { pub struct Img { pub w: usize, pub h: usize, pub c: usize, pub px: Vec<u8> }
    pub fn resize(i: &Img, w: usize, h: usize, f: Filter) -> Img;  pub fn to_l(i: &Img) -> Img;
    pub fn affine_bicubic(i: &Img, m: [f64; 6], fill: u8) -> Img;  pub fn gaussian_blur_l(i: &Img, r: f32) -> Img; }
pub fn load_frame(path: &Path) -> Result<Img>;                                       // 1920x1080 RGB
pub fn match_map(frame: &Img) -> String;
pub fn consensus(samples: &[Sample]) -> String;
pub fn visual_vote(frames: &[PathBuf]) -> Result<Object>;
pub trait Ocr: Sync { fn read(&self, image: &Img, mode: u8) -> Result<Vec<String>>; }
pub struct Tesseract { /* 4 workers, 8 pages per process, equal crops read once */ }
pub fn observe(frame: &Img, game: &str, ocr: &dyn Ocr) -> Result<Sample>;
pub fn collect(frames: &[PathBuf], game: &str, cancel: &dyn Cancel) -> Result<(Vec<Sample>, Vec<Json>)>;
```

### Package 2: `cv-rules` (pure functions, no files or clock)

Ports HUD analysis, screen and feed interpretation, places, titles, synthesis, taxonomy, folder rules, details. Done when the whole-library replay matches.

```rust
pub fn normalize(text: &str) -> String;            pub fn classify(text: &str) -> Vec<String>;
pub fn closest<'a>(text: &str, names: &'a [String], minimum: f64) -> Option<&'a str>;
pub fn game_key(name: &str) -> String;             pub fn canonical(name: &str) -> String;     pub fn family(game: &str) -> &'static str;
pub fn interpret(game: &str, samples: &[Sample], corpus: &[String]) -> Object;
pub fn analyze(samples: &[Sample], game: &str, callouts: Option<&[Json]>, segments: &[ClipEvidence], interval: f64) -> Object;
pub fn pack(samples: &[Sample]) -> Json;           pub fn unpack(raw: &Json, interval: f64) -> Vec<Sample>;
pub fn corroborate(hud: Object, segments: &[ClipEvidence], seconds_per_segment: f64) -> Object;
pub fn describe(metadata: Object, game: &str, recording: &Object, hud: &Object, duration: f64) -> Object;
pub fn places(game: &str, samples: &[Sample], counts: &Object) -> Object;
pub fn clip_title(game: &str, name: &str, when: &str, events: &[Json], facts: &Object) -> String;
pub fn game_from_filename(name: &str) -> String;
pub fn synthesize(/* same arguments as synthesis.py */) -> Object;   pub fn merge_clip_evidence(parts: &[ClipEvidence]) -> ClipEvidence;
pub fn classify_tags(evidence: &ClipEvidence, game: &str) -> Object; pub fn taxonomy_definition() -> Json;
pub fn folder_rules(game: &str, events: &[Json]) -> Vec<String>;     pub fn details(clip: &Object) -> Vec<Json>;
```

### Package 3: `cv-library` (database, files, search)

Ports storage, discovery, fingerprint, recorders, recording, filters, search, folder generation, activity, logbook, monitoring. Done when the two engines read each other's databases and the path-hiding cases pass with Windows paths.

```rust
pub struct Storage;                                // one method per public method of storage.py, same names
impl Storage { pub fn open(dir: &Path) -> Result<Self>;
    pub fn discover_clip(&self, path: &Path, fingerprint: &str, requeue_unavailable: bool) -> Result<(i64, i64, bool)>;
    pub fn put_artifact(&self, clip: i64, stage: &str, fingerprint: &str, id: &ProviderIdentity, prompt: &str, payload: &Json, vector: Option<&[f64]>) -> Result<()>;
    pub fn get_artifact(&self, clip: i64, stage: &str) -> Result<Option<Object>>;
    pub fn complete_clip(&self, clip: i64, metadata: &Object, vector: &[f64]) -> Result<()>;
    pub fn list_clips(&self, params: &Object) -> Result<Vec<Object>>; }
pub fn fingerprint_file(path: &Path) -> Result<String>;
pub fn identify(path: &Path, probe: &Json) -> Option<Found>;        pub fn recording_info(path: &Path, probe: &Json) -> Object;
pub fn scan(storage: &Storage, root: &Path, assume_stable: bool) -> Result<ScanResult>;
pub fn search(storage: &Storage, embed: Option<&dyn EmbeddingProvider>, query: &str, limit: usize) -> Result<(Vec<Object>, String)>;
pub fn generate_folders(storage: &Storage) -> Result<Object>;
pub fn redact(text: &str, clip: Option<&Path>, private: &[String]) -> String;
pub struct Logbook;   pub struct Run;              // activity.Run: enter, work, skip, failed, complete
pub struct Coordinator;                            // set_game_active, tick, start, stop
```

### Package 4: `cv-engine` (models, pipeline, server, Windows)

Ports media, providers, downloads, pipeline, server, CLI. Owns `native/` build scripts, process handling and the end-to-end tests. Starts with the fake providers against the stubs. Done when one recorded JSONL session gives equal answers on both engines.

```rust
pub fn default_data_dir() -> Result<PathBuf>;
pub struct Media { /* ffmpeg, ffprobe, frame_width */ }
impl Media { pub fn probe(&self, p: &Path) -> Result<ProbeResult>;   pub fn extract_frames(&self, p: &Path, out: &Path, seconds: f64) -> Result<Vec<PathBuf>>;
    pub fn extract_audio(&self, p: &Path, out: &Path, streams: usize) -> Result<Vec<PathBuf>>;   pub fn rewrap(&self, p: &Path, out: &Path) -> Result<PathBuf>; }
pub fn parse_evidence(raw: &str) -> Result<ClipEvidence>;            // tolerant parser from mlx.py
pub enum VisionModel { Qwen25Vl7b, Qwen35_9b }                       // setting "visionModel"
pub struct LlamaVision;  pub struct WhisperCli;  pub struct BgeCpu;  pub struct Fake;
pub struct Hardware { pub gpu: String, pub total: u64, pub free: u64 }
pub fn choose_files(model: VisionModel, hw: &Hardware) -> ModelPlan;
pub struct Downloads;  impl Downloads { pub fn plan(&self, keys: &[&str]) -> Result<Vec<Json>>; pub fn run(&self, keys: &[&str], consent: Consent, on: &dyn Fn(Json)) -> Result<()>; }
pub struct Backend;    impl Backend { pub fn open(dir: &Path, providers: ProviderFactory) -> Result<Arc<Self>>;
    pub fn dispatch(&self, method: &str, params: &Object) -> Result<Json>; pub fn on_event(&self, f: Box<dyn Fn(&str, Json) + Send + Sync>); }
pub fn serve(backend: Arc<Backend>, input: impl BufRead, output: impl Write + Send) -> Result<()>;
```

The app may call `Backend::dispatch` in-process or start `clipvault-engine.exe`. Prefer the separate program, as on the Mac: a crash in indexing does not close the window. Both use the same messages.

## 7. Risks and what could not be checked

- No Windows PC. Vulkan speed and correct output, driver crashes, memory use, whisper timing, game detection, SmartScreen and antivirus reactions are all unknown.
- Neither vision model has run in llama.cpp here. The Mac benchmark used MLX 4-bit files, so its ranking may not carry over to GGUF.
- Q3 and IQ4 quality on HUD text is unmeasured. Small text is where loss would show first.
- unsloth's Qwen3.5 file is a community conversion, not from Qwen.
- Tesseract's Windows build, language file and equal output are a separate check. The media spike has not finished building it.
- The SIFT port has about 1% differing descriptors. A borderline map (12 cells) can flip on a new frame.

## 8. Owner decisions, 2026-12-23

- Vision model: **Qwen3.5-9B** is the default on both the Mac and Windows. Keep `visionModel` as a setting with
  Qwen2.5-VL 7B as the lighter choice. On cards with too little memory, say so and recommend it. Never switch silently.
- The files in section 3.8 were approved and downloaded to the owner's Mac, with checksums verified. No other model
  file is approved for download, including Q4_K_S and Qwen3.5-4B.
- The heading font is Mona Sans (OFL-1.1).
- Open: PCs with 6 GB or less (benchmark Qwen3.5-4B, or accept slower partial-CPU runs), code signing, and testers
  with an 8 GB NVIDIA card and an AMD card.
