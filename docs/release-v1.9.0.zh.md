# Remote Control v1.9.0：双端发布说明

基于 HMSAngelo/remote-control 的 a9ff6eec9344fe44265f1d6a75dc321329abcb0b，并在独立副本中接续原先未提交的 v1.9 修改。

- **Android**：全屏根据串流帧率申请同分辨率显示模式，并向 SDR/HDR Surface 提交帧率提示。实际刷新率仍由系统决定。保留 v1.8.2 的滚轮开关和物理键盘自动隐藏。
- **剪贴板与文件**：Android 全屏控制中心可启用双向文本同步（默认关闭），也可单次发送文本。可从 Android 选择文件发往 Windows 的 Downloads\RemoteControl；电脑端在资源管理器复制文件后，可在 Android 控制中心保存到 Download/RemoteControl。目录请先压缩；不提供手机端图片剪贴板同步。文件互传使用双端 v1.9.0，发送端单文件上限 4 GiB。
- **局域网唤醒**：已配对设备连接这版 Windows 主机后可记住它提供的网卡 MAC；下次离线在设备卡片点“唤醒”。依赖主机网卡、供电和 WoL 设置，以及同一可广播局域网；发送成功不代表主机已开机。
- **Windows**：显卡与 DXGI 支持时可用全屏 VRR 低延迟呈现。HDR10 交换链补充静态元数据，亮度值为显示端估计，并非从原始内容测得的 MaxCLL/MaxFALL。
- **声音与输入**：Android 控制中心可切换低延迟音频，并独立调整触控板指针和滚轮倍率（50%–200%）。实际音频延迟取决于输出设备，遇到断续可关闭低延迟。
- **AV1**：有兼容的硬件编码和解码路径时自动协商，也可选择编码偏好；不支持时回退 HEVC/H.264。没有做跨厂商实测，不承诺带宽或画质提升比例。
- **端内更新**：两端默认走本仓库 GitHub Releases，不再回源上游 CNB；Windows 继续校验 Ed25519 签名，Android 检查 APK 签名。没有发布 GitHub Release；本次请手动安装。发布资产名为 remote-control.exe、remote-control.apk、latest.json；Windows 安装器可另附。配置仓库 Actions 的 UPDATE_SIGNING_KEY 和现有 Android 签名 secrets 后再发版；私钥不得加入仓库。首次发布应在同一个 Release 放齐 APK 和 EXE。

## 复现与回退

- Windows：用 MSVC/Windows SDK 环境，设置 RC_BUILD_VERSION=1.9.0，运行 cargo build --release --locked -p remote-control。将生成的 remote-control.exe 复制为 dist/remote-control-v1.9.0-windows-x64.exe，再用 Inno Setup 的 ISCC.exe 编译 installer/remote-control.iss。
- Android：用 JDK 17、Gradle 8.11.1、SDK 35 和 NDK 27.2.12479018，先构建 arm64-v8a 的 librc_android.so 到 jniLibs/arm64-v8a，再用原签名运行 :app:testDebugUnitTest 和 :app:assembleRelease。与 release.yml 一样由 RC_BUILD_VERSION 设置发布版本。
- 保留旧包。Windows 需要回退时，先备份设置和配对资料，再用旧 EXE 或旧安装器。Android 不支持常规覆盖降级；不得为了回退直接卸载而不备份应用数据。源码原工作目录不变；补丁可反向应用到同版本干净副本。
