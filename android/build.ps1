param(
    [string]$SdkRoot = $env:ANDROID_SDK_ROOT,
    [string]$NdkRoot = $env:ANDROID_NDK_HOME,
    [string]$JdkRoot = $env:JAVA_HOME,
    [string]$Entry = "$PSScriptRoot/demo.tsx",
    [switch]$Smoke,
    [ValidateSet('arm64-v8a', 'x86_64')][string]$Abi = 'arm64-v8a'
)
$ErrorActionPreference = "Stop"
function Invoke-BuildTool($exe) {
    & $exe @args
    if ($LASTEXITCODE) { throw "$exe failed ($LASTEXITCODE)" }
}
$tools = (Resolve-Path "$SdkRoot/build-tools/35.0.0").Path
$platform = (Resolve-Path "$SdkRoot/platforms/android-35/android.jar").Path
$llvm = (Resolve-Path "$NdkRoot/toolchains/llvm/prebuilt/windows-x86_64").Path.Replace('\','/')
$bin = (Resolve-Path "$JdkRoot/bin").Path
$entry = (Resolve-Path $Entry).Path
$triple = if ($Abi -eq 'x86_64') { 'x86_64-linux-android' } else { 'aarch64-linux-android' }
$suffix = $triple.Replace('-', '_')
Set-Item "env:CC_$suffix" "$llvm/bin/clang.exe"
Set-Item "env:CFLAGS_$suffix" "--target=$($triple)21"
Set-Item "env:AR_$suffix" "$llvm/bin/llvm-ar.exe"
if (!$env:LIBCLANG_PATH) { $env:LIBCLANG_PATH = Split-Path (Get-Command clang.exe).Source }
Set-Item "env:BINDGEN_EXTRA_CLANG_ARGS_$suffix" "--sysroot=`"$llvm/sysroot`" --target=$($triple)21"
Set-Item "env:CARGO_TARGET_$($suffix.ToUpperInvariant())_LINKER" "$llvm/bin/$($triple)21-clang.cmd"
Set-Item "env:CARGO_TARGET_$($suffix.ToUpperInvariant())_RUSTFLAGS" '-C link-arg=-Wl,-z,max-page-size=16384'
$build = "$PSScriptRoot/target/package"
$main = "$PSScriptRoot/app/src/main"
$target = "$PSScriptRoot/target"
$manifest = "$main/AndroidManifest.xml"
$sources = @("$main/java/dev/apus/MainActivity.java")
if ($Smoke) {
    $build = "$target/smoke-$Abi"
    $manifest = "$PSScriptRoot/smoke/AndroidManifest.xml"
    $sources += "$PSScriptRoot/smoke/Smoke.java"
} elseif ($Abi -ne 'arm64-v8a') {
    $build = "$target/package-$Abi"
}
New-Item -ItemType Directory -Force "$build/classes", "$build/assets", "$build/lib/$Abi" | Out-Null
Push-Location $build
try {
    Invoke-BuildTool node "$PSScriptRoot/../packages/apus-compiler/src/cli.mjs" $entry assets/main.js
    Invoke-BuildTool cargo build --manifest-path "$PSScriptRoot/Cargo.toml" --target-dir $target --release --locked --target $triple -j1
    Copy-Item "$target/$triple/release/libapus_android.so" "lib/$Abi/"
    Get-ChildItem classes/dev/apus/*.class -ErrorAction SilentlyContinue | Remove-Item
    Invoke-BuildTool "$bin/javac" -J-Xmx192m -source 8 -target 8 -bootclasspath $platform -d classes @sources
    Invoke-BuildTool "$bin/java" -Xmx256m -cp "$tools/lib/d8.jar" com.android.tools.r8.D8 --thread-count 1 --min-api 21 --lib $platform (Get-ChildItem classes/dev/apus/*.class).FullName
    Invoke-BuildTool "$tools/aapt2" link -o raw.apk -I $platform --manifest $manifest
    Invoke-BuildTool "$bin/jar" uf raw.apk classes.dex assets/main.js "lib/$Abi/libapus_android.so"
    Invoke-BuildTool "$tools/zipalign" -f -P 16 4 raw.apk aligned.apk
    if (!(Test-Path debug.keystore)) {
        Invoke-BuildTool "$bin/keytool" -genkeypair -keystore debug.keystore -storepass android -alias androiddebugkey -keyalg RSA -validity 10000 -dname 'CN=Android Debug' -noprompt
    }
    Invoke-BuildTool "$bin/java" -Xmx128m -jar "$tools/lib/apksigner.jar" sign --ks debug.keystore --ks-pass pass:android --out apus-debug.apk aligned.apk
    Invoke-BuildTool "$bin/java" -Xmx128m -jar "$tools/lib/apksigner.jar" verify --verbose apus-debug.apk
    Invoke-BuildTool "$tools/zipalign" -c -P 16 4 apus-debug.apk
    Get-Item apus-debug.apk | Select-Object FullName,Length
} finally { Pop-Location }
