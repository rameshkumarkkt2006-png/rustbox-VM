$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
$AndroidDir = Join-Path $RootDir "android"
$BuildDir = Join-Path $RootDir "target\apk-build"

$JavaHome = if ($env:JAVA_HOME) { $env:JAVA_HOME } else { "C:\Users\hp\.local\android-toolchain\jdk" }
$AndroidSdk = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT } else { "C:\Users\hp\.local\android-toolchain\sdk" }
$BuildTools = Join-Path $AndroidSdk "build-tools\34.0.0"
$PlatformJar = Join-Path $AndroidSdk "platforms\android-34\android.jar"
$NdkDir = Join-Path $AndroidSdk "ndk\26.3.11579264"
$NdkBin = Join-Path $NdkDir "toolchains\llvm\prebuilt\windows-x86_64\bin"

$env:JAVA_HOME = $JavaHome
$env:ANDROID_SDK_ROOT = $AndroidSdk
$env:PATH = "$JavaHome\bin;$BuildTools;$NdkBin;$env:PATH"

Write-Host "[1/6] Building librustbox_app.so for aarch64-linux-android (release)..."
Push-Location $RootDir
try {
    $LinkerCmd = Join-Path $NdkBin "aarch64-linux-android26-clang.cmd"
    $ArExe = Join-Path $NdkBin "llvm-ar.exe"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $LinkerCmd
    $env:CC_aarch64_linux_android = $LinkerCmd
    $env:AR_aarch64_linux_android = $ArExe

    cargo build -p rustbox-app --target aarch64-linux-android --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
}
finally {
    Pop-Location
}

$SoPath = Join-Path $RootDir "target\aarch64-linux-android\release\librustbox_app.so"
if (-not (Test-Path $SoPath)) {
    throw "ERROR: Missing $SoPath"
}
& (Join-Path $NdkBin "llvm-strip.exe") --strip-all $SoPath
$JniLibsDir = Join-Path $AndroidDir "app\src\main\jniLibs\arm64-v8a"
New-Item -ItemType Directory -Force -Path $JniLibsDir | Out-Null
Copy-Item -Force $SoPath (Join-Path $JniLibsDir "librustbox_app.so")

Write-Host "[2/6] Compiling resources with aapt2..."
if (Test-Path $BuildDir) { Remove-Item -Recurse -Force $BuildDir }
New-Item -ItemType Directory -Force -Path `
    (Join-Path $BuildDir "res_compiled"), `
    (Join-Path $BuildDir "classes"), `
    (Join-Path $BuildDir "dex"), `
    (Join-Path $BuildDir "apk_stage\lib\arm64-v8a") | Out-Null

$Aapt2 = Join-Path $BuildTools "aapt2.exe"
& $Aapt2 compile --dir (Join-Path $AndroidDir "res") -o (Join-Path $BuildDir "res_compiled\")
if ($LASTEXITCODE -ne 0) { throw "aapt2 compile failed" }

$FlatFiles = (Get-ChildItem (Join-Path $BuildDir "res_compiled\*.flat")).FullName
& $Aapt2 link `
    -I $PlatformJar `
    --manifest (Join-Path $AndroidDir "AndroidManifest.xml") `
    --min-sdk-version 26 `
    --target-sdk-version 28 `
    -o (Join-Path $BuildDir "base.apk") `
    @FlatFiles
if ($LASTEXITCODE -ne 0) { throw "aapt2 link failed" }

Write-Host "[3/6] Compiling MainActivity.java -> classes.dex..."
& (Join-Path $JavaHome "bin\javac.exe") `
    -source 11 -target 11 `
    -classpath $PlatformJar `
    -d (Join-Path $BuildDir "classes") `
    (Join-Path $AndroidDir "src\com\rustbox\vm\MainActivity.java")
if ($LASTEXITCODE -ne 0) { throw "javac failed" }

$ClassFiles = (Get-ChildItem (Join-Path $BuildDir "classes\com\rustbox\vm\*.class")).FullName
& (Join-Path $BuildTools "d8.bat") `
    --min-api 26 `
    --lib $PlatformJar `
    --output (Join-Path $BuildDir "dex") `
    @ClassFiles
if ($LASTEXITCODE -ne 0) { throw "d8 failed" }

Write-Host "[4/6] Packaging native library & DEX into APK..."
$UnalignedApk = Join-Path $BuildDir "unaligned.apk"
Copy-Item -Force (Join-Path $BuildDir "base.apk") $UnalignedApk

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::Open($UnalignedApk, [System.IO.Compression.ZipArchiveMode]::Update)
try {
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $BuildDir "dex\classes.dex"), "classes.dex", [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $SoPath, "lib/arm64-v8a/librustbox_app.so", [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null

    $ReadElf = Join-Path $NdkBin "llvm-readelf.exe"
    $Needed = & $ReadElf -d $SoPath
    if ($Needed -match "libc\+\+_shared\.so") {
        $LibCpp = Join-Path $NdkDir "toolchains\llvm\prebuilt\windows-x86_64\sysroot\usr\lib\aarch64-linux-android\libc++_shared.so"
        if (Test-Path $LibCpp) {
            [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $LibCpp, "lib/arm64-v8a/libc++_shared.so", [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
        }
    }
}
finally {
    $zip.Dispose()
}

Write-Host "[5/6] Aligning APK..."
$AlignedApk = Join-Path $BuildDir "aligned.apk"
& (Join-Path $BuildTools "zipalign.exe") -f -p 4 $UnalignedApk $AlignedApk
if ($LASTEXITCODE -ne 0) { throw "zipalign failed" }

Write-Host "[6/6] Signing APK..."
$Keystore = Join-Path $AndroidDir "debug.keystore"
if (-not (Test-Path $Keystore)) {
    & (Join-Path $JavaHome "bin\keytool.exe") -genkeypair `
        -keystore $Keystore `
        -storepass android `
        -keypass android `
        -alias rustboxdebug `
        -keyalg RSA -keysize 2048 -validity 10000 `
        -dname "CN=RustBox VM,O=RustBox,C=US"
}

$OutApk = Join-Path $RootDir "RustBox-VM-arm64.apk"
$ApkSigner = Join-Path $BuildTools "apksigner.bat"
& $ApkSigner sign `
    --ks $Keystore `
    --ks-pass pass:android `
    --key-pass pass:android `
    --ks-key-alias rustboxdebug `
    --out $OutApk `
    $AlignedApk
if ($LASTEXITCODE -ne 0) { throw "apksigner sign failed" }

& $ApkSigner verify --verbose $OutApk
if ($LASTEXITCODE -ne 0) { throw "apksigner verify failed" }

Get-Item $OutApk | Select-Object Name, Length, LastWriteTime
Write-Host "SUCCESS: Built $OutApk"
