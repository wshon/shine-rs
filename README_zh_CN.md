[English Documentation](README.md)

# Shine-RS

一个基于 Shine 库的纯 Rust MP3 编码器实现。该项目严格遵循 Shine C 语言参考实现，提供完整的 MP3 Layer III 编码功能，支持各种采样率、比特率和声道配置。

自 0.2.0 起主要实现为 **Shine 4.0**（`toots/shine` 4.0.0）的完整移植，与 C 参考逐字节一致：默认 quality 1 启用心理声学模型（掩蔽阈值、噪声分配、bit reservoir、瞬态短块、逐帧 mid/side、低通），quality 0 为快速无模型路径；包含输入采样率转换（`shine_initialise_at`）与 Info 帧。旧版模块仍可在原模块路径下使用。

**项目地址**: https://github.com/wshon/shine-rs

[![License: LGPL-2.0](https://img.shields.io/badge/License-LGPL%202.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.70+-orange.svg)](https://www.rust-lang.org)

## 特性

- 🦀 **纯 Rust 实现** - 利用 Rust 的内存安全和性能优势
- 🎯 **严格遵循 Shine 4.0** - 4.0 栈与 Shine 4.0 C 实现逐字节一致
- 🎧 **心理声学模型** - quality 1（默认）含掩蔽、短块、M/S 编码与 reservoir；quality 0 快速路径
- 🔄 **重采样** - 以低于输入的采样率编码（`-r`、`shine_initialise_at`）
- 🚀 **AVX2 内核** - 运行时检测，支持时默认启用（`SHINE_KERNELS` / `kernels` 可选，plain 回退）
- 🎵 **完整的 MP3 Layer III 支持** - 实现完整的 MP3 编码流水线
- ⚡ **卓越性能** - 与 gcc 版 Shine C 持平或更快（1.10 倍），同指令集档位下反超 clang（x86-64-v3 时 1.03 倍）；详见「性能和兼容性」
- 🔧 **灵活配置** - 支持多种采样率、比特率和声道模式
- 📊 **标准兼容** - 符合 ISO/IEC 11172-3 标准
- 🧪 **全面测试** - 包含单元测试、集成测试和与 Shine 的对比验证
- 🛠️ **实用工具** - 提供 WAV 转 MP3 命令行工具和测试数据收集工具
- 📋 **调试支持** - 可选的调试日志和帧数限制功能

## 支持的格式

### 采样率
- **MPEG-1**: 32000, 44100, 48000 Hz
- **MPEG-2**: 16000, 22050, 24000 Hz  
- **MPEG-2.5**: 8000, 11025, 12000 Hz

### 比特率
- **MPEG-1**: 32-320 kbps
- **MPEG-2**: 8-160 kbps
- **MPEG-2.5**: 8-64 kbps

### 声道模式
- 单声道 (Mono)
- 立体声 (Stereo)
- 联合立体声 (Joint Stereo)
- 双声道 (Dual Channel)

## 快速开始

### 使用命令行工具

```bash
# 基本用法：WAV 转 MP3
cargo run -- tests/audio/inputs/basic/sample-3s.wav output.mp3

# 指定比特率和联合立体声
cargo run -- -b 192 -j input.wav output.mp3

# 快速路径（无心理声学模型）
cargo run -- -Q 0 input.wav output.mp3

# 重采样到推荐编码采样率
cargo run -- -r input.wav output.mp3

# 详细输出模式
cargo run -- -v input.wav output.mp3
```

### 作为库使用

```toml
[dependencies]
shine-rs = { git = "https://github.com/wshon/shine-rs" }
```

```rust
use shine_rs::{Mp3Encoder, Mp3EncoderConfig, StereoMode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 创建编码器配置
    let config = Mp3EncoderConfig::new()
        .sample_rate(44100)
        .bitrate(128)
        .channels(2)
        .stereo_mode(StereoMode::Stereo);
    
    // 创建编码器
    let mut encoder = Mp3Encoder::new(config)?;
    
    // 编码 PCM 数据
    let pcm_data = vec![0i16; encoder.samples_per_frame()];
    let mp3_frames = encoder.encode_interleaved(&pcm_data)?;
    
    // 完成编码
    let final_data = encoder.finish()?;
    
    println!("编码完成，生成 {} 字节 MP3 数据", final_data.len());
    Ok(())
}
```

> 💡 **提示**: 项目还提供了底层接口，直接对应 Shine C 实现。详见 [高级 API 使用指南](docs/HIGH_LEVEL_API.md)。

## 项目结构

```
shine-rs/
├── 📁 crate/                    # 发布的库代码 (shine-rs)
│   ├── src/                     # 核心 MP3 编码器实现
│   │   ├── bitstream.rs         # 比特流处理
│   │   ├── encoder.rs           # 主编码器（底层接口）
│   │   ├── mp3_encoder.rs       # 高级编码器接口
│   │   ├── huffman.rs           # Huffman 编码
│   │   ├── mdct.rs              # MDCT 变换
│   │   ├── quantization.rs      # 量化算法
│   │   ├── subband.rs           # 子带分析
│   │   ├── tables.rs            # 查找表
│   │   ├── reservoir.rs         # 比特池管理
│   │   ├── error.rs             # 错误处理
│   │   ├── types.rs             # 类型定义
│   │   └── lib.rs               # 库入口
│   ├── tests/                   # 库的单元测试
│   └── Cargo.toml               # 库配置
├── 📁 src/                      # CLI 工具代码
│   ├── main.rs                  # WAV 转 MP3 命令行工具
│   ├── util.rs                  # 工具函数（WAV 读取、PCM 处理等）
│   └── lib.rs                   # CLI 工具库入口
├── 📁 tests/                    # 集成测试和基准测试
│   ├── encoder_benchmark.rs     # 性能基准测试
│   ├── encoder_validation_*.rs  # 编码器验证测试
│   └── audio/                   # 测试音频文件
├── 📁 ref/shine/                # Shine C 参考实现
├── 📁 docs/                     # 项目文档
└── 📁 scripts/                  # 辅助脚本
```

### 核心算法流程

```
PCM 输入 → 子带滤波 → MDCT 变换 → 量化循环 → Huffman 编码 → 比特流输出
```

每个步骤都严格按照 Shine C 实现，确保算法的正确性和输出的一致性。

## 开发状态

✅ **已完成** - 该项目已实现完整的 MP3 编码功能：

- [x] 项目结构和基础设施
- [x] 配置管理模块
- [x] 查找表和常量
- [x] 比特流写入器
- [x] 子带滤波器（32 频带分析）
- [x] MDCT 变换（修正离散余弦变换）
- [x] 量化循环（比特率控制）
- [x] Huffman 编码器
- [x] 主编码器集成
- [x] 与 Shine 输出完全一致验证
- [x] **性能优化** - 按编译器/指令集不同与 Shine C 持平或更快（见下文基准）
- [x] **代码质量** - 零编译警告，通过所有静态检查
- [x] **性能基准测试** - 完整的 Shine-RS vs Shine 性能对比系统

### 质量保证

- **算法验证**: 所有核心算法都与 Shine C 实现逐行对比验证
- **输出一致性**: 生成的 MP3 文件与 Shine 输出完全相同（SHA256 哈希匹配）
- **全面测试**: 包含单元测试、集成测试、属性测试、回归测试和性能基准测试
- **标准符合**: 严格遵循 ISO/IEC 11172-3 MP3 标准
- **代码质量**: 零编译警告，通过 clippy 静态检查
- **性能验证**: 通过真实音频文件验证，确保优化不影响算法正确性

## 构建和测试

```bash
# 构建项目
cargo build --release

# 运行所有测试
cargo test

# 运行性能基准测试（纯编码口径，需 shine-ref 源码）
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh

# 运行集成测试
cargo test --test integration_full_pipeline_validation

# 使用新的参考验证系统
cargo test encoder_validation_cicd

# 运行命令行工具
cargo run --release tests/audio/inputs/basic/sample-3s.wav output.mp3
```

### 性能基准测试

```bash
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh
```

对比结果见下方「性能和兼容性」。

### 调试和开发

```bash
# 启用调试日志
RUST_LOG=debug cargo run --release input.wav output.mp3

# 限制编码帧数（调试用）
cargo run --release input.wav output.mp3 --max-frames 5

# 运行性能基准测试（纯编码口径，需 shine-ref 源码）
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh

# 详细输出模式
cargo run --release input.wav output.mp3 --verbose
```

## 性能和兼容性

### 🚀 性能优势

本项目在保持算法完全一致的前提下，实现了卓越的编码性能：

#### 性能对比

对比 Shine-RS 与原始 Shine C 的**纯编码速度**：两端均先把音频解码到内存，再只测量编码核心（`shine_initialise` + 编码循环 + `flush`），不含文件读取与写入。

复现方式（需 shine-ref 源码）：

```bash
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh
```

Shine 4.0 移植实测（2026-12，KVM 虚拟机内 Ryzen 9 5950X；30 秒音乐，44.1 kHz / 128 kbps / 立体声，质量 1；交错重复取中位；所有配置下输出与 Shine C 逐字节一致）：

| 构建 | 指令集档位 | 编码耗时 | 相对 clang generic |
|---|---|---|---|
| Rust | 可移植基线（`generic`，SSE2） | ~0.22 s | 0.95–0.96x |
| Rust | `x86-64-v3`（AVX2 档） | ~0.18–0.20 s | 1.01–1.07x |
| Rust | `native`（仓库默认，见下） | ~0.20 s | 1.06–1.07x |
| Shine C (gcc) | `generic` | ~0.22 s | 0.85x |
| Shine C (clang) | `generic` | ~0.19 s | 1.00x |
| Shine C (clang) | `x86-64-v3` | ~0.20 s | 1.03x |
| Shine C (clang) | `native` | ~0.17–0.19 s | 1.08–1.16x |

同档位配对（均为 `x86-64-v3`，已验证两边二进制零 AVX-512 指令）：Rust 为 clang 版 Shine C 的 **1.03x**（同档位反超）。相对可移植基线下的 gcc 版 Shine C，Rust 为 **1.10x**。

说明：

- 仓库内构建经 `.cargo/config.toml` 默认 `target-cpu=native`；CI 因 runner 跨机型共享 `target/` 缓存而覆盖为可移植基线。拟将下限升至 `x86-64-v3`（2013 年后 CPU）实测与 `native` 在噪声内无差异。
- 与 clang 的同档位剩余差距集中在分支/gather 重的循环（`count1_region`、`new_choose_table`）。移植侧的收益来自消除冗余拷贝（谱行、step 缓存槽）、切片形式的循环以及小量化助手的强制内联——全部保持输出不变，已由 oracle 矩阵验证逐字节一致。
- 此前的 1.14–1.35 倍数字（2026-11-19，4.0 移植前、不同测试框架）不再适用于 4.0 移植，已由上述实测替代。


#### 技术优势

- **算法保真**: 所有参考配置下与 Shine C 输出逐字节一致
- **MDCT 热循环无溢出分支**: 回绕加法与 C 的 `+=` 一致，经 debug 溢出检查验证
- **量化热循环无逐次 abs**: 直接复用每 granule 预计算一次的 `xrabs` 绝对值数组（值完全一致，含 `i32::MIN` 的饱和情形）
- **LLVM LTO**: 全链接时优化，`codegen-units=1`，本地构建经 `.cargo/config.toml` 使用 `target-cpu=native`（CI 使用可移植基线）

### 算法特征

- **算法优化**: 基于 Shine 的定点 C 实现移植
- **编码速度**: 按编译器/指令集不同与 Shine C 持平或更快（见上表）
- **输出**: 与 Shine C 逐字节一致，经 SHA256 对照参考文件验证

### 兼容性

生成的 MP3 文件与以下解码器完全兼容：

- FFmpeg/libmp3lame
- Windows Media Player
- VLC Media Player
- 各种移动设备播放器
- 所有符合 MP3 标准的播放器

### 质量保证

- **位级精确**: 与 Shine 生成完全相同的 MP3 比特流
- **标准符合**: 严格遵循 ISO/IEC 11172-3 标准
- **回归测试**: 防止算法修改引入的问题
- **持续验证**: 每次修改都与 Shine 输出对比验证

## 文档

- [项目结构说明](docs/PROJECT_STRUCTURE.md) - 详细的项目组织结构
- [测试数据框架](docs/TEST_DATA_FRAMEWORK.md) - 测试数据收集和验证系统
- [帧数限制功能](docs/FRAME_LIMIT_FEATURE.md) - 调试和测试的帧数限制功能
- [帧数限制快速参考](docs/FRAME_LIMIT_QUICK_REFERENCE.md) - 帧数限制功能的快速使用指南
- [高级 API 使用指南](docs/HIGH_LEVEL_API.md) - 高级接口的使用方法
- [日志系统使用指南](docs/LOGGING_SYSTEM.md) - 调试日志的配置和使用
- [音频文件标准化](docs/AUDIO_FILES_STANDARDIZATION.md) - 测试音频文件的组织规范
- [验证记录](docs/VERIFICATION_RECORD.md) - 与 Shine 实现的验证记录
- [性能基准测试](tests/encoder_benchmark.rs) - Shine-RS vs Shine 性能对比

## 许可证

本项目采用 GNU Library General Public License v2.0 (LGPL-2.0) 发布。详见 [LICENSE](LICENSE) 文件。

## 贡献

欢迎贡献！在提交代码前，请确保：

1. 遵循项目的编码规范（严格按照 Shine 实现）
2. 所有测试通过，包括与 Shine 的对比验证
3. 代码通过 `cargo clippy` 检查，无警告
4. 为新功能添加相应的测试用例

## 致谢

本项目基于 [Shine](https://github.com/toots/shine) MP3 编码器库开发，谨向所有为该项目付出努力的开发者致以诚挚感谢。感谢 Gabriel Bouvigne 创作原始核心代码，Pete Everett 完成定点数运算移植以适配无 FPU 设备，Patrick Roberts 实现多平台适配与库化重构，同时感谢 Savonet 团队对该项目的长期维护与迭代，为开源社区提供了高质量的定点数 MP3 编码方案。

Shine-RS 严格遵循 Shine 的核心算法实现，延续其定点数编码优势，确保 MP3 编码的质量稳定性与标准符合性（兼容 ISO/IEC 11172-3 标准），同时通过 Rust 语言特性实现了显著的性能提升。
