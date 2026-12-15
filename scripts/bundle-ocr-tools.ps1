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
    $tmp = Join-Path $env:TEMP 'quiet-ocr-bundle'
    New-Item -ItemType Directory -Force $tmp | Out-Null

    # --- Tesseract (UB Mannheim, includes chi_sim + eng tessdata) ---
    # Installer is NSIS: /S = silent, /D= = target dir (last, unquoted).
    $tessExe = Join-Path $tmp 'tesseract-setup.exe'
    $tessInstall = Join-Path $tmp 'tesseract-install'
    if (!(Test-Path "$tessInstall\tesseract.exe")) {
        Invoke-WebRequest -Uri 'https://github.com/UB-Mannheim/tesseract/releases/download/v5.4.0.20240606/tesseract-ocr-w64-setup-5.4.0.20240606.exe' -OutFile $tessExe -UseBasicParsing
        & $tessExe /S /D=$tessInstall
        # NSIS may take a moment to extract; wait for the binary.
        for ($i = 0; $i -lt 30 -and !(Test-Path "$tessInstall\tesseract.exe"); $i++) { Start-Sleep -Seconds 1 }
    }
    if (!(Test-Path "$tessInstall\tesseract.exe")) { throw 'Tesseract did not install' }
    # Keep the exe, its DLLs and the full tessdata (chi_sim, eng, osd, ...).
    Copy-Item "$tessInstall\tesseract.exe" $tessDst -Force
    Get-ChildItem (Join-Path $tessInstall '*.dll') -ErrorAction SilentlyContinue | Copy-Item -Destination $tessDst -Force
    if (Test-Path (Join-Path $tessInstall 'tessdata')) {
        Copy-Item (Join-Path $tessInstall 'tessdata') (Join-Path $tessDst 'tessdata') -Recurse -Force
    }
    # Guard: ensure the Chinese model really shipped.
    if (!(Test-Path (Join-Path $tessDst 'tessdata\chi_sim.traineddata'))) {
        throw 'chi_sim.traineddata missing from Tesseract install'
    }

    # --- Poppler (pdftoppm for PDF first-page rasterization) ---
    $popZip = Join-Path $tmp 'poppler.zip'
    $popSrc = Join-Path $tmp 'poppler-src'
    if (!(Test-Path (Join-Path $popSrc 'Library\bin\pdftoppm.exe'))) {
        Invoke-WebRequest -Uri 'https://github.com/oschwartz10612/poppler-windows/releases/download/v26.09.0-0/Release-26.09.0-0.zip' -OutFile $popZip -UseBasicParsing
        Expand-Archive -Path $popZip -DestinationPath $popSrc -Force
    }
    $pdftoppm = Get-ChildItem $popSrc -Recurse -Filter 'pdftoppm.exe' | Select-Object -First 1
    if (!$pdftoppm) { throw 'pdftoppm.exe not found in Poppler archive' }
    $libDir = $pdftoppm.Directory.Parent.FullName   # .../Library
    Copy-Item (Join-Path $libDir 'bin') (Join-Path $popDst 'bin') -Recurse -Force
    if (Test-Path (Join-Path $libDir 'share')) {
        Copy-Item (Join-Path $libDir 'share') (Join-Path $popDst 'share') -Recurse -Force
    }

    Write-Output "OCR tools bundled into $tools"
    Get-ChildItem $tools | Select-Object Name, @{N='SizeMB';E={[math]::Round((Get-ChildItem $_.FullName -Recurse -File | Measure-Object Length -Sum).Sum / 1MB, 1)}}
} finally { Pop-Location }
