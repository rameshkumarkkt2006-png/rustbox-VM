# RustBox VM — VirtualBox-Style Rust VM Manager & Hypervisor Controller for Android

**RustBox VM** is a lightweight, low-RAM, VirtualBox-inspired Android virtual machine manager written in **Rust** (`rustbox-core` + `rustbox-app`) with a minimal pure-Android `NativeActivity` bridge.

## Key Features
- **Written in Rust for Low RAM & Tiny APK Size**: Pure Rust UI (`egui`/`eframe` + `glow`) and pure Rust core (`ureq` + `rustls`, QCOW2 v3 disk creator, ISO9660 generator, RFB/VNC client, Termux `.deb` installer).
- **ARM64 & x86_64 Support**: Run ARM64 Linux/Windows and external x86_64/ARM64 ISOs via modular on-demand `qemu-system-aarch64`, `qemu-system-x86_64`, EDK2 UEFI (`QEMU_EFI.fd` / `OVMF.fd`), and `swtpm` TPM 2.0.
- **Automatic Windows TPM / SecureBoot / RAM / CPU / NRO Bypass**: Pure-Rust ISO9660 generator builds `rustbox-tpm-bypass.iso` containing `autounattend.xml` and `BYPASS.CMD` (`LabConfig` registry keys + `BypassNRO=1`) and auto-mounts it alongside your Windows ISO.
- **Zero Driver Issues (`Compat` Mode)**: Uses inbox-supported `ich9-ahci` SATA/IDE storage, `e1000e`/`e1000` networking, `ramfb`/`std` VGA, and `usb-tablet` + `usb-kbd` HID devices so installers detect drives, display, network, and touch input out of the box—plus optional one-click `virtio-win.iso` download for VirtIO acceleration.
- **Built-in 1-Click ISO Store & External ISO Auto-Detect**:
  - Direct official CDN downloads for **Alpine Linux (ARM64 & x86_64)**, **Debian 13 Netinst (ARM64 & x86_64)**, **Ubuntu 24.04.5 Server (ARM64)**, **TinyCorePure64 (x86_64)**, and **VirtIO Windows Drivers**.
  - Guided Windows 11/10 ARM64 & x86_64 presets + external URL 1-click downloader + phone storage `.iso` picker with automatic architecture (`ARM64` vs `x86_64`) and OS (`Windows` vs `Linux`) detection.
- **Embedded VNC Display + Virtual Touchscreen Keys**: Renders VM output inside the app with touch-to-mouse forwarding, virtual `Ctrl+Alt+Del`, `Shift+F10`, `Esc`, `Tab`, `Win`, `F2`, `F12`, and text input.

## Build Output
- Installable Android APK: `RustBox-VM-arm64.apk`
- Rebuild script: `./android/build_apk.sh`
- Desktop test run: `cargo run -p rustbox-app`
- Core unit tests: `cargo test --workspace`
