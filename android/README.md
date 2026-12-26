# Apus Android

The host logs failures in asynchronous callbacks, desktop replies and layout observers. It continues processing the frame and presents updates from successful callbacks.

Build the ARM64 demo on Windows with Rust, Node.js, JDK 17, Android SDK Platform 35, Build Tools 35.0.0 and NDK r27d. QuickJS needs host LLVM with libclang.dll. Set LIBCLANG_PATH to its directory or put clang.exe on PATH.

From the repository root in PowerShell, set ANDROID_SDK_ROOT, ANDROID_NDK_HOME and JAVA_HOME or pass -SdkRoot, -NdkRoot and -JdkRoot to the script.

    npm --prefix packages/apus-compiler ci
    rustup target add aarch64-linux-android
    cargo test --manifest-path android/Cargo.toml --locked -j1
    ./android/build.ps1

Use -Entry path/to/app.tsx to bundle another entry. The script signs with a local debug key in android/target/package. The APK requires arm64-v8a and Android 5.0 (API 21) or later.

The Activity runs QuickJS and CPU rendering on the UI thread. It handles taps, vertical dragging and basic IME composition, commit, deletion and Enter. Text selection and inertial scrolling are unsupported. Pause releases both pixel buffers and retains JS state until Activity destruction. The two buffers together use at most 32 MiB at 4,194,304 pixels, excluding renderer scratch space.

## Continuous integration

`.github/workflows/android.yml` runs on pull requests, pushes to main and manual dispatch. It checks formatting, host tests and Clippy in the standalone Android workspace. It uses the Windows 2025 runner's JDK 17, SDK 35, Build Tools 35.0.0 and NDK r27d (27.3.13750724) to build the ARM64 demo, verify its signature and check ZIP alignment. The `apus-debug-arm64` artifact contains only the APK. Each clean runner generates a new debug key, so an existing installation may have a different signature.

The regular jobs also build and verify the isolated ARM64 instrumentation APK and test the ADB script with simulated responses. To exercise the compiled demo locally after a default build, run these commands from the repository root. The Rust test locates Add one by its rendered color, taps it, checks the count is 1, then compares pixels after pause and resume.

    node --test android/smoke.test.mjs
    cargo test --manifest-path android/Cargo.toml --locked -j1 packaged_demo_counter -- --ignored

For a device run in GitHub Actions, choose **Run workflow** and enable **emulator**. Only this option builds the additional x86_64 smoke APK and provisions an API 35 image on a disposable Linux runner with KVM. The job transfers only the test APK between runners. The debug keystores remain on the build runner.

## Device and emulator smoke

Use a booted, unlocked test device in portrait with the Add one button visible. Put Android Platform Tools on PATH and replace SERIAL with an authorized serial from the first command. The second command checks boot, API, ABI and package availability without installing anything.

    adb devices -l
    node android/smoke.mjs SERIAL arm64-v8a

To exercise the demo on that device, build the isolated APK and explicitly request installation.

    ./android/build.ps1 -Smoke
    node android/smoke.mjs SERIAL arm64-v8a --run

For an existing x86_64 emulator, use the x86_64-linux-android Rust target, pass `-Abi x86_64` to the smoke build and replace `arm64-v8a` with `x86_64` in both Node commands.

The runner refuses an existing `dev.apus.smoke` package. It installs with replacement disabled, runs Android instrumentation and removes the test package after a confirmed install, even on test failure. Interruptions or lost connectivity can leave the test package installed. The test uses the real Activity, JNI and demo bundle. It draws the content view offscreen, dispatches a tap within the view, checks for a changed frame and calls the pause and resume callbacks to check frame restoration. It does not capture the device screen or change device settings.

## Manual device checks

For the regular demo APK, check for `arm64-v8a` and API 21 or later.

    adb devices -l
    adb -s SERIAL shell getprop ro.product.cpu.abilist
    adb -s SERIAL shell getprop ro.build.version.sdk
    adb -s SERIAL shell pm path dev.apus

For a fresh install on a test device, first confirm that `dev.apus` is absent. Skip installation if the package is already present.

    adb -s SERIAL install -R android/target/package/apus-debug.apk

On a device with the demo installed, tap Add one, rotate and resume, then check that the count persists. Enter a note with the keyboard open and drag the page in landscape to check scrolling and insets.
