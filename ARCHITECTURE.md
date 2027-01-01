# Frostveil 技术架构设计（MVP v0.1）

Frostveil 是一款受桌面氛围层设计启发的**原生轻量级 macOS 桌面下雪应用**，从零原创设计实现，采用 **Rust 共享物理内核 + C-ABI 零拷贝桥接 + macOS 原生 Swift/Metal 渲染** 架构，为后续扩展至 Windows（DirectX/wgpu）与 Linux（Wayland/OpenGL ES）预留清晰边界。

---

## 1. 系统分层架构

```
┌────────────────────────────────────────────────────────────────────┐
│                       Web 交互预览 Demo                             │
│          (web-demo/index.html — 同源物理模型，浏览器直接试玩)          │
└────────────────────────────────────────────────────────────────────┘

┌────────────────────────────────────────────────────────────────────┐
│                    macOS 原生壳层 (macos/)                          │
│  AppDelegate (菜单栏 UI / 电源监听)   OverlayWindow (穿透 / 隐藏截屏) │
│  WindowTracker (CGWindowList / Dock) MetalRenderer (MTKView/Metal) │
└─────────────────────────────────┬──────────────────────────────────┘
                                  │ Swift <-> C-ABI (frostveil.h)
                                  ▼
┌────────────────────────────────────────────────────────────────────┐
│                  C-ABI 桥接层 (crates/frostveil-ffi)                │
│     不透明句柄 FvWorld / POD 渲染缓冲零拷贝导出 (staticlib)           │
└─────────────────────────────────┬──────────────────────────────────┘
                                  │ Rust Crate 依赖
                                  ▼
┌────────────────────────────────────────────────────────────────────┐
│                平台无关物理引擎 (crates/frostveil-core)               │
│  风场 WindField │ 粒子系统 Flake │ Z-序遮挡裁剪 │ 1D 高度场积雪与坍塌   │
│  鼠标扫雪力场   │ 拖窗惯性滑落   │ 关窗/最小化雪块坠落与粉尘炸裂        │
└────────────────────────────────────────────────────────────────────┘
```

---

## 2. 核心模块设计

### 2.1 物理模拟内核 (`crates/frostveil-core`)
* **坐标系约定**：统一采用屏幕逻辑像素坐标系（左上角 `(0, 0)`，右下角 `(width, height)`），屏蔽各 OS 坐标系差异（macOS AppKit 左下原点在 Swift 桥接层统一翻转）。
* **多层景深粒子 (`Flake`)**：每个雪花带 `depth ∈ [0.28, 1.0]`，决定绘制半径、下落终速、风力敏感度与透明度，营造自然空气透视感。
* **Z-序可见顶边裁剪**：每帧按从前到后的顺序接收桌面窗口矩形 `WindowSurface`，对每个窗口顶边执行区间减法，计算出**未被前方窗口遮挡**的可积雪区间；被覆盖区域的雪不会隔空堆积。
* **一维高度场积雪 (`SurfaceDrift`)**：
  * 每个可积雪表面（地面、Dock、各可见窗口顶边）维护离散采样柱（默认 `cell_width = 3.0 px`）。
  * **圆角衰减**：窗口左右两端按圆角半径 `corner_radius` 构造最大高度包络，让积雪贴合 macOS 圆角窗口边缘。
  * **自然休止角坍塌（Angle of Repose）**：每帧对相邻柱执行松弛扩散，限制最大斜率，自动形成平滑雪丘。
  * **融化（Melt）**：按设定速率缓慢削减高度场，防止积雪无限制挡住屏幕。
* **动态交互**：
  * **鼠标扫雪**：计算全局指针速度，在经过积雪带时按速度方向削去积雪并生成飞溅粒子 (`SprayParticle`)。
  * **拖窗/摇窗滑落**：通过窗口 ID 追踪上一帧位置与速度/加速度；横向快速移动或抖动时按惯性剥离顶面积雪转为自由落体喷散；窗口竖直上移时积雪随窗口托举，骤降时产生脱离坠落。
  * **关窗/最小化坠落**：窗口 ID 从当前帧消失时，其全部积雪按连续块打包为 `FallingChunk` 下落，击中下方窗口或地面时碎裂为粉尘粒子并部分重新堆积。

### 2.2 C-ABI 零拷贝桥接 (`crates/frostveil-ffi`)
* 导出稳定 C 头文件 `include/frostveil.h` 与 Clang `module.modulemap`，Swift 通过 SwiftPM `systemLibrary` / C target 直接调用，无需第三方桥接框架。
* 渲染数据采用连续内存数组（`FvFlakeVertex`、`FvParticleVertex`、`FvDriftColumn`），`step()` 完成后就地刷新扁平缓冲，Swift/Metal 通过指针直接拷贝进 `MTLBuffer`，避免每帧堆分配与对象桥接开销。

### 2.3 macOS 原生实现 (`macos/`)
* **点击穿透与透明覆盖层 (`OverlayWindow`)**：
  * 每个 `NSScreen` 对应一个无边框 `NSWindow`，设置 `isOpaque = false`、`backgroundColor = .clear`、`ignoresMouseEvents = true`、`hasShadow = false`。
  * `collectionBehavior` 包含 `.canJoinAllSpaces`、`.stationary`、`.ignoresCycle`，可选 `.fullScreenAuxiliary` 支持全屏应用上方覆盖。
  * **截图/录屏隐藏**：关闭“截图中显示”时设置 `window.sharingType = .none`，macOS 合成器会在截屏与屏幕共享流中自动剔除该窗口；开启时切回 `.readOnly`。
* **窗口与 Dock 追踪 (`WindowTracker`)**：
  * 定时（~20–30 Hz，而非每渲染帧）调用 `CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)` 获取标准层级窗口（`layer == 0`），过滤自身与透明辅助窗口。
  * 对比 `screen.frame` 与 `screen.visibleFrame` 推算 Dock 位置与顶边，将所有表面按 Z-序送入 Rust 内核。
* **Metal GPU 渲染 (`MetalRenderer` + `Shaders.metal`)**：
  * 基于 `MTKView`（`CAMetalLayer.isOpaque = false`），用 3 条极简渲染管线完成全部绘制：
    1. 雪花 Instanced Quad（片段着色器计算柔和径向羽化与景深透明度）；
    2. 飞溅粉尘 / 坠落雪块 Instanced Quad；
    3. 积雪高度场三角带（Triangle Strip），带顶部微弱高光与柔和轮廓。
* **低功耗与电源治理 (`AppDelegate`)**：
  * 监听 `NSWorkspace.screensDidSleepNotification`、`sessionDidResignActiveNotification`、屏幕锁定及 `NSProcessInfoPowerStateDidChange`（低电量模式自动降帧至 30 FPS，锁屏/休眠完全暂停渲染循环）。

---

## 3. 演进路线

| 阶段 | 目标 | 关键交付 |
| --- | --- | --- |
| **v0.1（当前已完成）** | 核心闭环、光学挂壁雨、四档分级与自由风向 | `frostveil-core`（14 项单元测试）、`frostveil-ffi`、macOS Swift+Metal（雪/光学挂壁雨/湿痕着色器/四档预设/五态风向）、Universal `.dmg` 打包脚本与 CI、Web 交互 Demo |
| **v0.2** | macOS 真机精细打磨 | 多屏跨屏漂移、Accessibility API 精准圆角识别、开机自启（`SMAppService`）、Sparkle 自动更新、Developer ID 签名与公证 |
| **v0.3** | 更多季节与氛围扩展 | 秋叶翻滚、樱花飘落、柔和自然白噪音、本地实时天气同步 |
| **v0.4** | 跨端与 AI 景深 | Windows（Rust+Win32+DirectX/wgpu）复用 `frostveil-core`、壁纸单目深度估计（CoreML/ONNX） |
