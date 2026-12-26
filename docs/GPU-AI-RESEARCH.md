# vpaint: local GPU AI options (research notes)

Researched 2026-12-26 via Camoufox session `vpaint-gpu-ai` (public pages only, no login). Target stack given by the task: Rust, eframe/egui 0.31.1, wgpu 24, Vulkan, AMD Radeon 780M iGPU, Rust 1.98. No vpaint source was edited.

This is a source digest for later agents. It is not a design approval and not a legal opinion. Where a number was not on the page, it is marked unknown rather than filled in.

## 0. Premise: “AI tools only run on CPU”

That premise is about **desktop inference defaults**, not about Samsung, and not about vpaint’s existing renderer.

- vpaint already has a GPU: eframe 0.31.1 pins `wgpu` **24.0.0** ([eframe 0.31.1 Cargo.toml](https://docs.rs/crate/eframe/0.31.1/source/Cargo.toml), `version = "24.0.0"`). crates.io’s current wgpu, read the same day, is **31.0.1** ([wgpu crate](https://crates.io/crates/wgpu)). Do not bump wgpu inside this app just to chase an ML crate.
- A neural-net runtime does **not** automatically use that wgpu device. ONNX Runtime’s default is CPU. There is **no Vulkan execution provider** in the ort EP widget (see §3). WebGPU EP exists but is experimental and was marked unsupported in the Linux widget.
- Samsung Galaxy AI is **not** a CPU-only product. Official pages describe a mix of on-device processing and cloud processing, and several generative photo tools require a Samsung account and a network. See §1.
- On this iGPU, AMD’s own ROCm 10.2.0 matrix **does** list Radeon 780M (`gfx1103`) and ships an ONNX Runtime 1.29 build ([matrix entry](https://rocm.docs.amd.com/en/latest/compatibility/compatibility-matrix.html?fam=ryzen&gpu=amd-ryzen-9-270&os=ubuntu&gfx=gfx1103)). That is a separate system stack from pyke `ort` prebuilts and from the app’s wgpu device. It is not a reason to depend on ROCm for vpaint.

## 1. Samsung Galaxy AI / One UI photo tools

### What official pages actually name

| Feature (as written on the page) | Source | Network / account | Notes |
|---|---|---|---|
| Photo Assist, Generative edit, Edit suggestions, Sketch to image, Portrait studio, Live effect, Instant Slow-mo, Audio eraser, Auto trim, Best face, AI erase, Creative studio, Galaxy Enhance-X | [Samsung US ANS10000934](https://www.samsung.com/us/support/answer/ANS10000934/) | **“A Samsung account and internet connection is required.”** Generative Edit resizes to **up to 12MP**. Galaxy AI watermark on AI-generated images. Requires Android 14 / One UI 6.1+ on select devices. | Page copyright line says 2026. |
| Photo Assist: Sketch, Remove, Reframe, Rescale | [Samsung UK Photo Assist](https://www.samsung.com/uk/support/mobile-devices/how-to-use-galaxy-ai-features-on-photo-assist/), updated **30 January 2026** | Enable via Settings > Galaxy AI > Photo Assist. This page does not itself say on-device vs cloud. | “Rescale” here is generative reframing, not a classical super-resolution upscaler. |
| Object Eraser | [Samsung UK Object Eraser](https://www.samsung.com/uk/support/mobile-devices/how-to-remove-unwanted-objects-from-photos-on-your-galaxy-phone/), updated **20 October 2026** | Page does **not** say a network is required. It is a Gallery Labs / editor tool: tap or draw, Erase, Save. Availability depends on provider/model. | This is the closest official page to a classic local eraser. It does not name NPU, GPU, or CPU. |
| Galaxy AI marketing + privacy | [samsung.com/us/galaxy-ai](https://www.samsung.com/us/galaxy-ai/) | User can choose processing **“either locally on device or out in the cloud”** in privacy settings. Footnote 4: **Photo Assist may require a network connection and Samsung Account**; may resize; visible watermark. Footnote 5: Creative Studio **requires** network + account. | “On-device” on this page is also used for Knox / Personal Data Engine, which is not the photo model. |
| FAQ on the same marketing page | same URL | Galaxy AI from S24 series onward; features vary by region, model, One UI. Some features need a Samsung Account. Terms and usage limits may change; some use may become paid. | |

**“AI Select”** was not found as an official feature name on the Samsung pages opened. Do not invent it. Closest documented selection tools are Photo Assist object selection and Edit suggestions. Circle to Search was not opened; do not describe it from memory.

**“Upscale”** as a Galaxy AI brand was not documented on these pages. Enhance-X is listed as a separate app (blur removal, brightness). Do not equate it with Real-ESRGAN.

### On-device vs cloud — what is primary vs secondary

Primary (Samsung):

- Generative photo tools on the US support page require account + internet, cap output at 12MP, and watermark.
- Photo Assist “may” require network + account (marketing footnote 4).
- A privacy control exists to prefer on-device **or** cloud for Galaxy AI data processing. That sentence is not a promise that every photo model runs locally.
- Object Eraser’s UK how-to does not mention a network.

Secondary, useful but not Samsung-primary — [Samsung Photography Academy, Object Eraser and Photo Assist](https://www.samsungphotographyacademy.com/blog/samsung-object-eraser-photo-assist):

- Says classic Object Eraser (from the S21 era, later brought to older phones) is described as **on-device** and does not need internet; no watermark mentioned in Samsung’s instructions.
- Says Generative Edit (S24, January 2024) used **Google Imagen 2 via Google Cloud**, so internet + Samsung Account, with a watermark.
- Says One UI 8.5 (S26 announced 25 February 2026; older phones from 6 May 2026) split Photo Assist into AI eraser, Move, Create, Style, and that SamMobile describes an on-device toggle for **AI eraser and Move**. The general “Process data only on device” toggle is said to disable Photo Assist on One UI 7.
- This page cites Samsung support URLs and SamMobile. **SamMobile was not opened in this session.** Treat the on-device toggle as reported, not re-verified.

Hardware: these Samsung pages do **not** say “CPU”. They say on-device vs cloud. They also do not name the NPU in the text captured here, so this report does not claim a specific NPU block.

## 2. Upscalers

| Tool | What it is | License (as read) | GPU path | Fit for vpaint |
|---|---|---|---|---|
| **Anime4K** | Real-time anime upscale/denoise **shaders**, not a heavy SRGAN. Optimized for native 1080p anime. Author says it is not a replacement for SRGAN on very degraded sources. | **MIT** ([repo](https://github.com/bloc97/Anime4K), LICENSE link) | GLSL for mpv/MPC. README lists [Anime4K-rs](https://github.com/andraantariksa/Anime4K-rs), [Anime4K-WebGPU](https://github.com/Anime4KWebBoost/Anime4K-WebGPU), Anime4KCPP, Magpie. | **Best first tool.** Port GLSL → WGSL and run on the existing wgpu 24 device. No weights, no download, line-art friendly. A Rust port existing is not proof it matches v4 or wgpu 24 — read it before depending on it. |
| **Real-ESRGAN** | Practical blind SR. Models: `RealESRGAN_x4plus` (photos), `RealESRGAN_x4plus_anime_6B` (anime, 6 RRDB, smaller), `realesr-animevideov3` (XS video, also x1–x3), `realesr-general-x4v3` (tiny general). | Code **BSD-3-Clause** ([repo](https://github.com/xinntao/Real-ESRGAN)). Paper: ICCVW 2021. | Official GPU path for AMD/Intel/NVIDIA is **[Real-ESRGAN-ncnn-vulkan](https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan)** (ncnn + Vulkan). Tiled, so seams are possible. Python path is PyTorch. | Good quality, wrong integration if pulled in-process. Optional **sidecar binary**, not a crate inside eframe. Exact `.pth` byte sizes were **not** rendered on the release page captured; do not invent them. Names and URLs are in [v0.2.5.0 notes](https://github.com/xinntao/Real-ESRGAN/releases/tag/v0.2.5.0) and [model zoo](https://github.com/xinntao/Real-ESRGAN/blob/master/docs/model_zoo.md). |
| **Real-CUGAN** | Anime SR, architecture compatible with waifu2x. 2x/3x/4x, several denoise strengths, “conservative” mode. README says 2022-02-17 ncnn build for mobile and **AMD GPUs**. Windows CUDA package is NVIDIA-or-CPU. | **MIT**, Copyright 2022 bilibili ([LICENSE](https://github.com/bilibili/ailab/blob/main/Real-CUGAN/LICENSE)). | ncnn for AMD; CUDA package is not the 780M path. | Same sidecar story as Real-ESRGAN. Prefer Anime4K in-process first; Real-CUGAN only if a downloaded anime model is explicitly wanted. Weight byte size not captured. |
| **waifu2x** | Original anime (and photo) CNN upscaler. README says development moved to **nunif**. Recommends waifu2x-ncnn-vulkan for Windows users. | Code **MIT** ([repo](https://github.com/nagadomi/waifu2x)). Demo art has its own CC BY-NC note; that is not the code license. | Historical CUDA/Torch7. Practical GPU path cited by the author is ncnn-vulkan. | Older and weaker than Anime4K v4 / Real-ESRGAN anime on the Anime4K author’s own comparison page. Not the one to start with. |

Anime vs photo: Anime4K, Real-ESRGAN anime_6B, Real-CUGAN, and waifu2x are line-art/anime tools. `RealESRGAN_x4plus` is the photo model and will over-sharpen drawings. For a paint app, ship a line-art shader first; offer a photo model only as an explicit mode.

## 3. Runtimes vs the current wgpu 24 / eframe stack

Versions read 2026-12-26:

| Crate / stack | Version seen | GPU story | Use in vpaint? |
|---|---|---|---|
| wgpu (crates.io) | **31.0.1** | Vulkan, Metal, D3D12, OpenGL, WebGPU | App is **not** on this. |
| eframe 0.31.1 | pins **wgpu 24.0.0** | optional `wgpu` feature | This is the device AI must not fight with. |
| [ort](https://github.com/pykeio/ort) / [crates.io](https://crates.io/crates/ort) | **2.0.0-rc.15**, “wrapper for ONNX Runtime **1.31**”. MIT + Apache-2.0. | EP widget and [EP docs](https://ort.pyke.io/perf/execution-providers): CUDA, TensorRT, TensorRT-RTX, **DirectML (Windows)**, CoreML, MIGraphX, OpenVINO, oneDNN, XNNPACK (from source), QNN, CANN, NNAPI, TVM (from source), ACL, Vitis, RKNPU, Azure, **WebGPU**, WebGL, WebNN. **No Vulkan EP. No ROCm EP in the widget.** | Possible for **CPU** ONNX later. Not a drop-in GPU for 780M. |
| WebGPU EP | same ort page, notes section | “experimental and may produce incorrect results/crashes”. Binaries for Windows, macOS, Linux. **Linux backend is Vulkan and OpenGL/GLES.** Widget still labeled WebGPU **Unsupported** on the Linux x86-64 view after “Show unsupported EPs”. | Do not bet phase 1 on it. Own device, not the eframe wgpu device. |
| ONNX Runtime upstream EP list | [onnxruntime.ai/docs/execution-providers](https://onnxruntime.ai/docs/execution-providers/) | Table includes CUDA, TensorRT, **DirectML**, **AMD MIGraphX**, **WebGPU**, OpenVINO, QNN, CoreML, XNNPACK. **“AMD ROCm (deprecated)”** is in that summary table. No Vulkan EP. | Upstream deprecation and AMD’s ROCm build disagree. See below. |
| ROCm 10.2.0 on 780M | [matrix](https://rocm.docs.amd.com/en/latest/compatibility/compatibility-matrix.html?fam=ryzen&gpu=amd-ryzen-9-270&os=ubuntu&gfx=gfx1103), page stamp **2026-08-28** | Lists **AMD Ryzen 9 270 (Radeon 780M)**, architecture RDNA 3, LLVM **gfx1103**, codename Hawk Point. Ubuntu 26.04.1 and 24.04.5, inbox kernel driver. AI table: PyTorch 2.15.0, ONNX Runtime **1.29.0**, MIGraphX 2.19.0, JAX, TensorFlow, vLLM, SGLang. `gfx1103` appears many times in the selector HTML, so other SKUs may share the target. **Only the Ryzen 9 270 row was opened.** | Real, but a system install. Not the same binary as ort 1.31 prebuilts. Do not require it for the app to start. |
| [burn](https://github.com/tracel-ai/burn) | crates.io **0.22.1**. Apache-2.0 (LICENSE-APACHE linked). | GPU via **CubeCL**, not the old burn-wgpu crate. README matrix: NVIDIA CUDA; AMD **ROCm + Vulkan + WebGPU**; Apple Metal; Intel Vulkan/WebGPU. | Separate compiler and Vulkan runtime. Do not link it next to wgpu 24 for one filter. |
| [CubeCL](https://github.com/tracel-ai/cubecl) | Apache-2.0 + MIT links | `#[cube]` kernels → CUDA, HIP, Metal, **Vulkan**, WebGPU, CPU. Explicitly “sits between wgpu and Burn”. | Same process would mean **two Vulkan users**. No evidence in this session of shared-device interop with wgpu 24. |
| [candle](https://github.com/huggingface/candle) | README shows `Device::Cpu` and `Device::new_cuda`. | CUDA is the GPU example captured. **Vulkan not mentioned** in the captured README. | Not the 780M path unless a later page proves a Vulkan/Metal-only story. Metal does not help this machine. |
| [tract](https://github.com/sonos/tract) | README: ONNX/NNEF, CPU, NVIDIA/Apple GPUs, WASM, WebGPU demos. | No AMD Vulkan backend in the captured text. | Fine as a pure-Rust CPU experiment. Not the GPU plan. |

DirectML does not help a Linux 780M box. CUDA does not help. CoreML does not help.

Build/package impact if someone adds ort anyway: ort 2.0 is still an **rc**; it downloads or links ONNX Runtime (native dylibs; `copy-dylibs` is mentioned for CUDA/TensorRT/DirectML/WebGPU). That changes CI, rpath, and binary size even for CPU. WebGPU EP adds more dylibs and is called experimental. None of this shares eframe’s `wgpu::Device`.

## 4. Object erase / inpainting

| Model | License read this session | Size / format | Practical note |
|---|---|---|---|
| **LaMa** | **Apache-2.0** ([LICENSE](https://github.com/advimman/lama/blob/main/LICENSE)). HF mirror [smartywu/big-lama](https://huggingface.co/api/models/smartywu/big-lama) also `license: apache-2.0`. | `big-lama.zip` `usedStorage` **381428720 bytes** (~364 MiB) for the zip, not a measured ONNX file. Official README points at that HF zip because Yandex links died. | Strong classic eraser, resolution-robust (trained 256, used near 2k). Right *algorithm* for Object Eraser. Too heavy to vendor. ONNX exists in third-party apps (lama-cleaner / IOPaint); **an ONNX file size was not measured here.** |
| **MI-GAN** | Weights file is **MIT**, Copyright 2024 Picsart AI Research ([LICENSE-WEIGHTS](https://github.com/picsart-ai-research/MI-GAN/blob/main/LICENSE-WEIGHTS)). | Byte size **not captured**. Paper/README position it as ~10× smaller/faster than recent SOTA, aimed at phones. ONNX pipeline is in the repo. | **Best small eraser candidate** if a model is added. Confirm the code LICENSE (separate file) before packaging. IOPaint can run `--model migan`. |
| **MAT** | Repo history includes commit text **“Update License for Non-Commercial use”** ([repo](https://github.com/fenglinglwb/MAT)). Full license text was not opened. | Not measured. | **Do not ship.** Non-commercial flag is enough to drop it. |
| SD inpainting (1.5 / SDXL / PowerPaint / BrushNet) | See §6. IOPaint ([Apache-2.0](https://github.com/Sanster/IOPaint)) is a Python host for LaMa erase plus diffusion replace/outpaint. | Multi-GB checkpoints. | Reference app, not a dependency. Generative fill is phase “don’t”. |

IOPaint’s own README says GPU install instructions start with a **CUDA** PyTorch wheel. That is a hint: “supports GPU” in Python tools often means NVIDIA unless a Vulkan/ncnn build is named.

## 5. Background removal / subject selection

| Model | License | Integration note |
|---|---|---|
| **U²-Net** | **Apache-2.0** ([repo](https://github.com/xuebinqin/U-2-Net)). | The usual open matting net. ONNX conversions are widespread (rembg and others) but **this session did not open a specific ONNX file to measure bytes.** Safe license class for a paint app. |
| **RMBG-1.4** | **Non-commercial.** Card: “Creative Commons license for non-commercial use”, license id `bria-rmbg-1.4`. Commercial use needs a Bria agreement. ([card](https://huggingface.co/briaai/RMBG-1.4)) | **Do not bundle.** Based on IS-Net per the card. |
| **RMBG-2.0** | **CC BY-NC 4.0.** “open source for non commercial use only”. Commercial license is a separate agreement. Built on BiRefNet. Input example is 1024×1024. ([card](https://huggingface.co/briaai/RMBG-2.0)) | **Do not bundle.** Quality is not a reason to ignore NC. |
| **BiRefNet** | Code **MIT**. Author states released **weights may be used commercially under MIT**, and that this is the author’s assessment, not legal advice, even if some training sets were research-only. ([README](https://github.com/ZhengPeng7/BiRefNet)) | Usable only after a human reads [that commercial-use note](https://github.com/ZhengPeng7/BiRefNet) in full. Heavier than U²-Net. V2 claims lower VRAM; figures given are for an RTX 5090, irrelevant as a 780M budget. |
| **SAM 2 / 2.1** | Checkpoints, demo, and training code **Apache-2.0** (Inter font / Noto emoji are SIL OFL and only matter for the demo). ([README](https://github.com/facebookresearch/sam2)) | Too big and too interactive (prompts, video memory) for a default brush tool. Not phase 1 or 2. |
| **MobileSAM** | **Apache-2.0**. README says ONNX export is supported. Author’s CPU figure: ~**3 s** on a Mac i5. ([repo](https://github.com/ChaoningZhang/MobileSAM)) | Only selection model worth a later experiment. 3 s is a click-to-mask tool, not a live brush. |

## 6. Denoise / sharpen / colorize

| Option | License | Role |
|---|---|---|
| Bilateral / unsharp / line-thin shaders | Implement yourself, or reuse Anime4K’s denoise/deblur shader ideas under **MIT** | **Do this on GPU.** No weights. Matches “sharpen / denoise” without a runtime. |
| **SCUNet** | **Apache-2.0** ([repo](https://github.com/cszn/SCUNet)). Blind denoise, Swin-Conv-UNet. | Reasonable later ONNX candidate. Size not measured. Heavier than a bilateral shader; do not start here. |
| **NAFNet** | **MIT**, Copyright 2022 megvii-model ([LICENSE](https://github.com/megvii-research/NAFNet/blob/main/LICENSE)). ECCV 2022 restoration baseline. | Same: later, not first. Activation-free CNN is friendlier to export than a Swin net, but that was not tested. |
| **DDColor** | **Apache-2.0** ([repo](https://github.com/piddnad/DDColor)). ICCV 2023. Has a tiny checkpoint as of the README news (2023-12-13). | Colorize is a product decision, not a GPU-path problem. Photo-oriented; can repaint anime into “realistic” color (their own Genshin example). Easy to ship the wrong look. Size not measured. |
| Real-ESRGAN `-dn` / `realesr-general-x4v3` | BSD-3 code | Denoise strength knob exists. Still an ncnn/PyTorch model, not a shader. |

## 7. Generative fill / edits

| Model | License read | Feasibility on a 780M paint app |
|---|---|---|
| SD 1.5 | **CreativeML OpenRAIL-M** ([card](https://huggingface.co/stable-diffusion-v1-5/stable-diffusion-v1-5)) | Smallest of this list, still a multi-GB download and a seconds-to-minutes feature. OpenRAIL has use restrictions; read them before distributing. Not in-process. |
| SDXL base | **OpenRAIL++-M** ([card](https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0)). Card tells VRAM-limited users to CPU-offload. | Worse fit than SD 1.5. Two-stage base+refiner if you follow the card. |
| FLUX.1-dev | **FluxDev Non-Commercial License**. Card: **12 billion** parameters. Outputs may be used personally/scientifically/commercially *as the license allows*; weights are not a free commercial bundle. ([card](https://huggingface.co/black-forest-labs/FLUX.1-dev)) | **Do not ship.** Wrong license and wrong size. |
| Qwen-Image | **Apache-2.0** ([card](https://huggingface.co/Qwen/Qwen-Image)) | License is the clean one. Model is still a generative foundation model, not a filter. |
| [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) | **MIT** code. News through **2026-12-10**. | The only local generative runtime that clearly names **Vulkan** plus CUDA/Metal/SYCL/OpenCL/CPU, and claims large models in **4 GB VRAM or less**. Supports SD 1.x/2.x, SDXL, SD3, FLUX.1/2/3, **Qwen-Image**. API “may change between releases”. | If generative fill is ever tried, this is an **optional sidecar**, not a crate in eframe. Still not phase 1. Quality will not match a phone’s cloud Imagen feature. |

780M is shared-memory RDNA3. ROCm 10.2 lists PyTorch and ORT for gfx1103, so a *dedicated* ML stack can see the GPU. That does not make an interactive Flux/SDXL brush realistic, and it does not make those weights small or, for Flux-dev, commercially shippable.

## 8. Recommendation for vpaint

### Phase 1 — do this, in the existing wgpu 24 device

Ship **shader tools**, not a model runtime.

1. Line-art upscale based on Anime4K (MIT), ported GLSL → WGSL, running on the same device as eframe. Keep a “photo” vs “line” switch even if photo is just a milder shader at first.
2. Cheap GPU denoise/sharpen (bilateral or Anime4K’s denoise/deblur modules, unsharp) and maybe line darken/thin. These are the parts of Galaxy’s editor that do not need a cloud.
3. No download, no extra .so, no CI weight cache, no license click-through.

Why this first: it answers the actual complaint (CPU-only AI) with the GPU the app already has, on the content vpaint draws (strokes, flat color, lines). Samsung’s own generative tools are cloud-backed and watermarked; copying them locally is the expensive, worse-looking path.

Tests: fixed RGBA fixtures (line, flat, photo, alpha, 1×1, odd sizes); compare against a CPU reference or checked-in hashes; assert alpha is preserved unless the tool says otherwise; run one frame on the 780M Vulkan device without a device loss; no `thread::sleep` in the UI path.

### Phase 2 — one optional downloaded model, still not a second graphics stack

Only after phase 1 is in use.

- **Erase:** MI-GAN ONNX (MIT weights) first. Fall back to considering LaMa (Apache-2.0, ~364 MiB zip) only if MI-GAN quality is unacceptable on drawings. Skip MAT.
- **Matte:** U²-Net (Apache-2.0). BiRefNet only after the commercial-use note is read. Never RMBG-1.4/2.0.
- **Runtime:** `ort` **CPU** (accept the rc and the dylib packaging cost, or don’t do phase 2). Do not block on WebGPU EP. Do not add burn/CubeCL. Do not require the user to install ROCm.
- **Optional GPU upscale:** document an external `realesrgan-ncnn-vulkan` / Real-CUGAN ncnn binary for people who want a real anime model. Do not vendor the binary or the weights. First-run download, license text beside the button, cache under the user dir, feature off by default.
- CI: unit-test the pre/post tensor layout with a **tiny random ONNX**, not with LaMa weights. No network in CI.

### Phase 3 — do not schedule

Generative fill, Sketch-to-image, Flux, SDXL, Qwen-Image, SAM 2. A Vulkan `stable-diffusion.cpp` sidecar is the least-bad implementation **if** a human later asks for it, with Qwen-Image (Apache-2.0) or SD 1.5 (OpenRAIL-M, restrictions read) and an explicit download. It will be slow, it will not match Galaxy cloud quality, and it must not run on the UI thread or inside the wgpu device.

### What not to do

- Do not tell users Galaxy AI is CPU-only, or that every Galaxy photo tool is on-device NPU. The pages say mixed on-device/cloud, and generative edit requires network.
- Do not upgrade eframe/wgpu just to match burn or wgpu 31.
- Do not put CubeCL’s Vulkan runtime in the same binary as wgpu 24 without a written interop plan. There isn’t one in the docs read here.
- Do not expect ort’s CUDA/DirectML/ROCm features to accelerate this Linux iGPU via the crates.io prebuilts. AMD’s ROCm 10.2 ORT 1.29 is a different package, and upstream still marks the ROCm EP deprecated.
- Do not ship NC weights (RMBG, FLUX.1-dev, MAT).
- Do not commit weights, and do not make CI download them.
- Do not promise Object Eraser quality from a shader. That needs phase 2.

## 9. Uncertainty (do not paper over)

- Date of this pass: **2026-12-26**. ROCm matrix page stamp: **2026-08-28**, ROCm **10.2.0**. ort **2.0.0-rc.15** / ORT **1.31** vs ROCm’s ORT **1.29.0**. Those will move.
- wgpu **31.0.1** on crates.io vs app **24.0.0**. Confirmed in eframe’s Cargo.toml, not by reading vpaint’s lockfile (source was not edited or required).
- Samsung on-device toggle for Photo Assist AI eraser/Move is from a secondary academy article citing SamMobile. Primary pages confirm network for generative tools and an on-device/cloud privacy choice, not the One UI 8.5 toggle.
- “AI Select” and a Galaxy “AI upscale” product name were **not** found on the pages opened.
- ROCm support was verified for **Ryzen 9 270 / Radeon 780M / gfx1103** only. Other 780M laptops (Phoenix vs Hawk Point vs later) need their own matrix row before anyone claims “ROCm works on this machine”.
- ort widget says WebGPU is unsupported on the viewed Linux x86-64 matrix; the same page’s notes say Linux WebGPU binaries exist and use Vulkan. Unresolved. Do not implement against either sentence alone.
- Upstream ORT docs say ROCm EP is deprecated; AMD ships ORT 1.29 inside ROCm 10.2 for this iGPU. Unresolved without an install test, which this research did not run.
- Exact ONNX/ncnn byte sizes for MI-GAN, U²-Net, BiRefNet, SCUNet, NAFNet, DDColor, Real-ESRGAN `.pth`, and Real-CUGAN weights were **not** captured. The only measured blob is `big-lama.zip` at 381428720 bytes.
- Candle Vulkan support was not disproved; it was absent from the README section captured.
- No performance numbers were measured on this 780M.

## Pages opened (Camoufox session `vpaint-gpu-ai`)

Samsung: [galaxy-ai](https://www.samsung.com/us/galaxy-ai/), [ANS10000934](https://www.samsung.com/us/support/answer/ANS10000934/), [UK Photo Assist](https://www.samsung.com/uk/support/mobile-devices/how-to-use-galaxy-ai-features-on-photo-assist/), [UK Object Eraser](https://www.samsung.com/uk/support/mobile-devices/how-to-remove-unwanted-objects-from-photos-on-your-galaxy-phone/), [Photography Academy](https://www.samsungphotographyacademy.com/blog/samsung-object-eraser-photo-assist).

Runtimes: [ort repo](https://github.com/pykeio/ort), [ort EPs](https://ort.pyke.io/perf/execution-providers), [ORT EP list](https://onnxruntime.ai/docs/execution-providers/), [burn](https://github.com/tracel-ai/burn), [CubeCL](https://github.com/tracel-ai/cubecl), [candle](https://github.com/huggingface/candle), [tract](https://github.com/sonos/tract), [wgpu crate](https://crates.io/crates/wgpu), [burn crate](https://crates.io/crates/burn), [ort crate](https://crates.io/crates/ort), [eframe 0.31.1 Cargo.toml](https://docs.rs/crate/eframe/0.31.1/source/Cargo.toml), [ROCm 10.2.0 780M row](https://rocm.docs.amd.com/en/latest/compatibility/compatibility-matrix.html?fam=ryzen&gpu=amd-ryzen-9-270&os=ubuntu&gfx=gfx1103).

Models: [Anime4K](https://github.com/bloc97/Anime4K), [Real-ESRGAN](https://github.com/xinntao/Real-ESRGAN), [model zoo](https://github.com/xinntao/Real-ESRGAN/blob/master/docs/model_zoo.md), [ncnn-vulkan](https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan), [Real-CUGAN](https://github.com/bilibili/ailab/tree/main/Real-CUGAN), [waifu2x](https://github.com/nagadomi/waifu2x), [LaMa](https://github.com/advimman/lama), [MI-GAN](https://github.com/picsart-ai-research/MI-GAN), [MAT](https://github.com/fenglinglwb/MAT), [IOPaint](https://github.com/Sanster/IOPaint), [U²-Net](https://github.com/xuebinqin/U-2-Net), [RMBG-1.4](https://huggingface.co/briaai/RMBG-1.4), [RMBG-2.0](https://huggingface.co/briaai/RMBG-2.0), [BiRefNet](https://github.com/ZhengPeng7/BiRefNet), [SAM 2](https://github.com/facebookresearch/sam2), [MobileSAM](https://github.com/ChaoningZhang/MobileSAM), [SCUNet](https://github.com/cszn/SCUNet), [NAFNet](https://github.com/megvii-research/NAFNet), [DDColor](https://github.com/piddnad/DDColor), [SD 1.5](https://huggingface.co/stable-diffusion-v1-5/stable-diffusion-v1-5), [SDXL](https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0), [FLUX.1-dev](https://huggingface.co/black-forest-labs/FLUX.1-dev), [Qwen-Image](https://huggingface.co/Qwen/Qwen-Image), [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp).
