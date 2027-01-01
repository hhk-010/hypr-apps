# vendor

Crates kept here with a fix, because their release does not build. The root `Cargo.toml` puts each in the place of
the one from crates.io (`[patch.crates-io]`).

- **`whisper-rs-sys`** 0.15.0 (Unlicense; the whisper.cpp in it is MIT), for rDictate. One line is taken out:
  `#include "rte.glsl"` in `whisper.cpp/ggml/src/ggml-vulkan/vulkan-shaders/copy_to_quant.comp`, which another file it
  includes brings in too. The shader then sets its rounding mode twice, which newer shaderc (2026.5) refuses, and the
  program does not link. whisper.cpp has taken the line out since. When a newer `whisper-rs` comes with that
  whisper.cpp, delete this folder and its line in the root `Cargo.toml`.
