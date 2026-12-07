[English Documentation](README.md)

# Shine-RS

一个基于 Shine 库的纯 Rust MP3 编码器实现。该项目严格遵循 Shine C 语言参考实现，提供完整的 MP3 Layer III 编码功能，支持各种采样率、比特率和声道配置。

自 0.2.0 起主要实现为 **Shine 4.0**（`toots/shine` 4.0.0）的完整移植，与 C 参考逐字节一致：默认 quality 1 启用心理声学模型（掩蔽阈值、噪声分配、bit reservoir、瞬态短块、逐帧 mid/side、低通），quality 0 为快速无模型路径；包含输入采样率转换（`shine_initialise_at`）与 Info 帧。旧版模块仍可在原模块路径下使用。从 0.1.x 升级见[更新日志](crate/CHANGELOG.md)的 *Migrating from 0.1.x* 一节。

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
- ⚡ **卓越性能** - 各指令集档位均快于 gcc 版 Shine C（1.24–1.28 倍），与 clang 版大致持平（0.98–1.09 倍，因档位而异）；详见[「性能和兼容性」](#性能和兼容性)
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

> 💡 **提示**: 项目还提供了底层接口，直接对应 Shine C 实现。详见 [mp3_encoder.rs](crate/src/mp3_encoder.rs)。

## 项目结构

```
shine-rs/
├── crate/
│   ├── src/                # 库代码：Shine 4.0 编码器，旧版模块仍在原路径
│   └── tests/              # crate 测试套件（比特流、MDCT、子带、边界等）
├── src/                    # 命令行工具（shine-rs-cli）
├── tests/                  # 工作区集成测试（金文件验证、C 对比等）
├── testing/                # 遗留测试夹具
├── ref/shine40/            # Shine 4.0 C 参考子模块（当前对照基准）
├── ref/shine/              # 4.0 之前的 C 参考子模块
├── docs/                   # 发布指南
├── scripts/                # 基准与 oracle 辅助脚本（bench/、oracle40/）
└── .github/workflows/      # CI（ci.yml、pr-checks.yml）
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

# 运行集成测试
cargo test --test integration_full_pipeline_validation

# 使用新的参考验证系统
cargo test encoder_validation_cicd

# 运行命令行工具
cargo run --release tests/audio/inputs/basic/sample-3s.wav output.mp3
```

### 调试和开发

```bash
# 启用调试日志
RUST_LOG=debug cargo run --release input.wav output.mp3

# 限制编码帧数（调试用）
cargo run --release input.wav output.mp3 --max-frames 5

# 详细输出模式
cargo run --release input.wav output.mp3 --verbose
```

## 性能和兼容性

### 🚀 性能优势

30 秒音乐（44.1 kHz / 128 kbps / 立体声，质量 1），Ryzen 9 5950X 虚拟机，两个交错 task-clock 会话取中位后平均（会话波动 ±3%）。纯编码耗时，不含文件读写。各行输出与 Shine C 逐字节一致。

复现：`SHINE_REF=ref/shine40 bash scripts/bench/build_and_run.sh`

| 指令集档位 | Rust | Shine C (gcc) | Shine C (clang) | Rust 对 gcc | Rust 对 clang |
|---|---|---|---|---|---|
| generic（可移植构建，运行时分发） | 0.202 s | 0.249 s | 0.209 s | 1.24x | 1.04x |
| x86-64-v3 | 0.191 s | 0.240 s | 0.208 s | 1.26x | 1.09x |
| native | 0.188 s | 0.242 s | 0.185 s | 1.28x | 0.98x |

比值为同档位速度比（>1 = Rust 更快）。已验证两边 v3 二进制零 AVX-512 指令。

说明：

- 本地构建默认 `target-cpu=native`（`.cargo/config.toml`），CI 用 generic 基线。v3 与 native 的实测速度在噪声内相同。
- generic 档的提升来自 psy/l3loop 循环的 multiversion 克隆、查表循环的边界提示，以及 fearless_simd 的 MDCT/attack 内核；filter 保留手写 AVX2（实测更快）。


#### 要点

- 输出与 Shine C 逐字节一致（Q0/Q1/重采样矩阵验证）。
- MDCT 热循环用 wrapping 加法，无溢出分支；量化复用预计算的 xrabs，不逐次算 abs。
- LTO，codegen-units=1。输出符合 ISO/IEC 11172-3，FFmpeg/VLC 等播放器可播。

## 文档

- [English Documentation](README.md)
- [发布指南](docs/PUBLISHING_GUIDE.md)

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
