# L-Hash

一个基于 [egui](https://github.com/emilk/egui) / eframe 的批量文件哈希工具，支持多算法并行计算、流式进度、结果复制与导出，界面支持中英文与深浅主题。

## 功能

- **多算法**：MD5、SHA1、SHA256、SHA512、CRC32，可任意勾选组合
- **批量处理**：添加文件或文件夹（递归展开），支持拖拽添加并插队
- **后台计算**：线程池并行处理多个文件，单文件多算法共享一次读取，实时显示进度，可单个取消或取消全部
- **卡片式结果**：每个文件一张卡片，显示状态（待计算 / 计算中 / 完成 / 错误 / 已取消）
- **可复制信息**：哈希值、大小、版本、修改时间、耗时均支持点击复制；没有版本信息的文件不显示版本行
- **导出报告**：一键复制全部结果，或导出为 TXT / JSON 报告
- **哈希比较**：粘贴目标哈希（每行一个，大小写不敏感），自动标记匹配 / 不匹配
- **界面设置**：元信息显隐、结果大小写、深浅主题、中英文切换（中文不可用时自动回退英文）

## 使用

直接运行可执行文件，或通过命令行传入文件 / 文件夹路径：

```powershell
.\L-Hash.exe
.\L-Hash.exe '.\file.xxx'
.\L-Hash.exe '.\a.txt' '.\b.zip'
.\L-Hash.exe '.\some-folder'
```

支持一次传入多个文件或文件夹，相对路径和绝对路径均可；传入的路径会在启动时自动加入列表并开始计算。

## 构建

需要 Rust（edition 2024）工具链。

```powershell
# 调试构建
cargo build

# 发布构建（启用 LTO、strip）
cargo build --release
```

产物位于 `target/release/l-hash.exe`。

Windows 下 `build.rs` 会嵌入应用清单和图标资源：

- 清单文件：`l-hash.manifest`
- 图标资源：`assets/icon.rc` → `assets/icon.ico`，构建脚本会自动查找 Windows SDK 中的 `rc.exe`（也可通过环境变量 `RC` 或 `RC_EXE` 指定路径）；找不到时会跳过 exe 图标资源，仅保留运行时窗口图标

## 测试

```powershell
cargo test
```

## 图标生成

图标由 `tools/gen_icon.py` 使用 Pillow 以代码绘制（放大镜 + 居中挂锁），生成 `assets/icon.png`（256×256）和多尺寸 `assets/icon.ico`（16/24/32/48/64/128/256）：

```powershell
python tools\gen_icon.py
```

修改图标后需要重新执行 `cargo build --release`，以同时更新窗口图标和 exe 内嵌图标。

## 项目结构

```
.
├── assets/
│   ├── icon.ico          # 多尺寸图标
│   ├── icon.png          # 256×256 图标（运行时窗口图标）
│   └── icon.rc           # Windows 图标资源脚本
├── src/
│   ├── main.rs           # 程序入口、窗口配置、命令行参数
│   ├── app.rs            # 界面与状态管理
│   ├── hash.rs           # 多算法流式哈希计算
│   ├── worker.rs         # 后台线程池与事件通道
│   ├── fileinfo.rs       # 文件元信息（大小、修改时间、PE 版本）
│   ├── export.rs         # TXT / JSON 导出与复制文本
│   ├── i18n.rs           # 中英文文案
│   └── util.rs           # 大小 / 时间 / 耗时格式化
├── tools/
│   └── gen_icon.py       # 图标绘制脚本
├── build.rs              # 嵌入清单与图标资源
├── l-hash.manifest       # Windows 应用清单
├── Cargo.toml
└── Cargo.lock
```

## AI 声明

本项目由 Trae + DeepSeek V4.1 Flash-1214 生成。