param(
    # Where the final exe lives (target/dist). Tools are placed in <OutDir>/tools.
    [string]$OutDir = 'target/dist'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    $tools = Join-Path $root "$OutDir/tools"
    $tessDst = Join-Path $tools 'tesseract'
    $popDst = Join-Path $tools 'poppler'
    New-Item -ItemType Directory -Force $tessDst, $popDst | Out-Null

    # Short, space-free paths: NSIS /D= cannot be quoted and breaks on spaces.
    $tessExe = 'C:\quiet-tesseract-setup.exe'
    $tessInstall = 'C:\quiet-tesseract'
    $installerUrl = 'https://github.com/UB-Mannheim/tesseract/releases/download/v5.4.0.20240606/tesseract-ocr-w64-setup-5.4.0.20240606.exe'

    # --- Tesseract (UB Mannheim, includes chi_sim + eng tessdata) ---
    if (!(Test-Path "$tessInstall\tesseract.exe")) {
        Write-Output "Downloading Tesseract installer..."
        Invoke-WebRequest -Uri $installerUrl -OutFile $tessExe -UseBasicParsing
        Write-Output ("Installer size: {0:N1} MB" -f ((Get-Item $tessExe).Length / 1MB))
        # NSIS: /S silent, /D= must be the LAST argument, unquoted, no trailing slash.
        $p = Start-Process -FilePath $tessExe -ArgumentList "/S /D=$tessInstall" -PassThru -Wait
        Write-Output "Installer exit code: $($p.ExitCode)"
        for ($i = 0; $i -lt 30 -and !(Test-Path "$tessInstall\tesseract.exe"); $i++) { Start-Sleep -Seconds 1 }
    }
    # Fallback: extract the NSIS archive with 7-Zip (preinstalled on the runner).
    if (!(Test-Path "$tessInstall\tesseract.exe")) {
        Write-Output "Silent install failed; extracting installer with 7-Zip..."
        $7z = "${env:ProgramFiles}\7-Zip\7z.exe"
        if (!(Test-Path $7z)) { $7z = "${env:ProgramFiles(x86)}\7-Zip\7z.exe" }
        if (!(Test-Path $7z)) { throw '7-Zip not found for Tesseract extraction fallback' }
        $extract = 'C:\quiet-tess-extract'
        New-Item -ItemType Directory -Force $extract | Out-Null
        & $7z x $tessExe "-o$extract" -y | Out-Null
        # The payload lives under $extract\`$INSTDIR` (or $extract\`$PLUGINSDIR`); find tesseract.exe.
        $found = Get-ChildItem $extract -Recurse -Filter 'tesseract.exe' | Select-Object -First 1
        if ($found) {
            New-Item -ItemType Directory -Force $tessInstall | Out-Null
            Copy-Item $found.FullName "$tessInstall\tesseract.exe" -Force
            Copy-Item (Join-Path $found.Directory.FullName '*.dll') $tessInstall -Force -ErrorAction SilentlyContinue
            $srcTessdata = Join-Path $found.Directory.FullName 'tessdata'
            if (Test-Path $srcTessdata) { Copy-Item $srcTessdata (Join-Path $tessInstall 'tessdata') -Recurse -Force }
        }
    }
    if (!(Test-Path "$tessInstall\tesseract.exe")) { throw 'Tesseract did not install or extract' }
    Write-Output ("Tesseract installed: {0}" -f (Get-ChildItem $tessInstall -File | Select-Object -ExpandProperty Name -First 6))

    # Keep the exe, its DLLs and the full tessdata (chi_sim, eng, osd, ...).
    Copy-Item "$tessInstall\tesseract.exe" $tessDst -Force
    Get-ChildItem (Join-Path $tessInstall '*.dll') -ErrorAction SilentlyContinue | Copy-Item -Destination $tessDst -Force
    if (Test-Path (Join-Path $tessInstall 'tessdata')) {
        Copy-Item (Join-Path $tessInstall 'tessdata') (Join-Path $tessDst 'tessdata') -Recurse -Force
    }
    # Language data is downloaded explicitly: NSIS/7-Zip extraction does not
    # reliably include chi_sim, and github.com/.../raw returns an LFS pointer.
    # raw.githubusercontent.com serves the real model (chi_sim ~537 KB, eng ~4 MB).
    $tessdataDir = Join-Path $tessDst 'tessdata'
    New-Item -ItemType Directory -Force $tessdataDir | Out-Null
    # chi_sim is essential. eng is best-effort (the installer's tessdata often
    # already has it; a failed eng download must not block the whole package).
    $chi = Join-Path $tessdataDir 'chi_sim.traineddata'
    if (!(Test-Path $chi) -or (Get-Item $chi).Length -lt 100000) {
        Write-Output "Downloading chi_sim.traineddata..."
        Invoke-WebRequest -Uri 'https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/main/chi_sim.traineddata' -OutFile $chi -UseBasicParsing
    }
    if (!(Test-Path $chi) -or (Get-Item $chi).Length -lt 100000) { throw 'chi_sim.traineddata download failed or is an LFS pointer' }
    Write-Output ("chi_sim.traineddata: {0:N0} KB" -f ((Get-Item $chi).Length / 1KB))
    $eng = Join-Path $tessdataDir 'eng.traineddata'
    if (!(Test-Path $eng) -or (Get-Item $eng).Length -lt 100000) {
        try {
            Write-Output "Downloading eng.traineddata (best effort)..."
            Invoke-WebRequest -Uri 'https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/main/eng.traineddata' -OutFile $eng -UseBasicParsing -TimeoutSec 90
        } catch { Write-Output "Warning: eng.traineddata download failed; chi_sim alone is sufficient." }
    }

    # --- Poppler (pdftoppm for PDF first-page rasterization) ---
    $popZip = 'C:\quiet-poppler.zip'
    $popSrc = 'C:\quiet-poppler-src'
    if (!(Test-Path (Join-Path $popSrc 'Library\bin\pdftoppm.exe'))) {
        Write-Output "Downloading Poppler..."
        Invoke-WebRequest -Uri 'https://github.com/oschwartz10612/poppler-windows/releases/download/v26.09.0-0/Release-26.09.0-0.zip' -OutFile $popZip -UseBasicParsing
        Write-Output ("Poppler zip: {0:N1} MB" -f ((Get-Item $popZip).Length / 1MB))
        Expand-Archive -Path $popZip -DestinationPath $popSrc -Force
    }
    $pdftoppm = Get-ChildItem $popSrc -Recurse -Filter 'pdftoppm.exe' | Select-Object -First 1
    if (!$pdftoppm) { throw 'pdftoppm.exe not found in Poppler archive' }
    $libDir = $pdftoppm.Directory.Parent.FullName   # .../Library
    Copy-Item (Join-Path $libDir 'bin') (Join-Path $popDst 'bin') -Recurse -Force
    if (Test-Path (Join-Path $libDir 'share')) {
        Copy-Item (Join-Path $libDir 'share') (Join-Path $popDst 'share') -Recurse -Force
    }
    # Runtime lookup in ocr_engine.rs / cli/src/ocr.rs expects tools/poppler/bin/pdftoppm.exe.
    # Fail the build here if the archive layout ever changes again.
    if (!(Test-Path (Join-Path $popDst 'bin/pdftoppm.exe'))) { throw 'pdftoppm.exe missing from tools/poppler/bin after bundling' }
    Write-Output "Poppler pdftoppm bundled."

    Write-Output "OCR tools bundled into $tools"
    Get-ChildItem $tools | Select-Object Name, @{N='SizeMB';E={[math]::Round((Get-ChildItem $_.FullName -Recurse -File | Measure-Object Length -Sum).Sum / 1MB, 1)}}
} finally { Pop-Location }
