$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$src = Split-Path -Parent $MyInvocation.MyCommand.Path
$pkg = Get-Content -Raw -Encoding UTF8 (Join-Path $src "package.json") | ConvertFrom-Json
$publisher = $pkg.publisher
$name = $pkg.name
$version = $pkg.version
$vsixPath = Join-Path $src "$name-$version.vsix"

if (Test-Path $vsixPath) {
    Remove-Item -Force $vsixPath
}

$contentTypesXml = @"
<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension=".json" ContentType="application/json" />
  <Default Extension=".js" ContentType="application/javascript" />
  <Default Extension=".md" ContentType="text/markdown" />
  <Default Extension=".png" ContentType="image/png" />
  <Default Extension=".txt" ContentType="text/plain" />
  <Default Extension=".vsixmanifest" ContentType="text/xml" />
  <Override PartName="/extension/LICENSE" ContentType="text/plain" />
</Types>
"@

$manifestXml = @"
<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="en-US" Id="$name" Version="$version" Publisher="$publisher" />
    <DisplayName>$($pkg.displayName)</DisplayName>
    <Description xml:space="preserve">$($pkg.description)</Description>
    <Tags>braiter,zg,chinese,programming-language,compiler,c99</Tags>
    <Categories>Programming Languages</Categories>
    <GalleryFlags>Public</GalleryFlags>
    <Properties>
      <Property Id="Microsoft.VisualStudio.Code.Engine" Value="$($pkg.engines.vscode)" />
      <Property Id="Microsoft.VisualStudio.Services.Links.Source" Value="https://github.com/tafei69/braiter.git" />
      <Property Id="Microsoft.VisualStudio.Services.Links.Repository" Value="https://github.com/tafei69/braiter.git" />
      <Property Id="Microsoft.VisualStudio.Services.Links.Support" Value="https://github.com/tafei69/braiter/issues" />
      <Property Id="Microsoft.VisualStudio.Services.Links.Learn" Value="https://tafei69.github.io/braiter/" />
      <Property Id="Microsoft.VisualStudio.Services.Branding.Color" Value="#0f172a" />
      <Property Id="Microsoft.VisualStudio.Services.Branding.Theme" Value="dark" />
    </Properties>
  </Metadata>
  <Installation>
    <InstallationTarget Id="Microsoft.VisualStudio.Code" />
  </Installation>
  <Dependencies />
  <Assets>
    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.Changelog" Path="extension/CHANGELOG.md" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Icons.Default" Path="extension/icon.png" Addressable="true" />
  </Assets>
</PackageManifest>
"@

$zip = [System.IO.Compression.ZipFile]::Open($vsixPath, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    function Add-TextEntry([string]$entryName, [string]$content) {
        $entry = $zip.CreateEntry($entryName, [System.IO.Compression.CompressionLevel]::Optimal)
        $stream = $entry.Open()
        $writer = New-Object System.IO.StreamWriter($stream, (New-Object System.Text.UTF8Encoding($false)))
        $writer.Write($content)
        $writer.Dispose()
        $stream.Dispose()
    }

    Add-TextEntry "[Content_Types].xml" $contentTypesXml
    Add-TextEntry "extension.vsixmanifest" $manifestXml

    $extFiles = @(
        "package.json",
        "extension.js",
        "language-configuration.json",
        "syntaxes/braiter.tmLanguage.json",
        "snippets/braiter.json",
        "README.md",
        "CHANGELOG.md",
        "LICENSE",
        "icon.png"
    )
    foreach ($rel in $extFiles) {
        $full = Join-Path $src ($rel -replace '/', '\')
        $entryName = "extension/$rel"
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $full, $entryName) | Out-Null
    }
} finally {
    $zip.Dispose()
}

Write-Host "[OK] Built VSIX package -> $vsixPath"

# Remove any old installed braiter extension folders (including legacy braiter-lang publisher)
$extDir = Join-Path $env:USERPROFILE ".vscode\extensions"
foreach ($pat in @("$publisher.$name-*", "tafei69.zheng-*", "zheng-lang.zheng-*")) {
    Get-ChildItem $extDir -Filter $pat -ErrorAction SilentlyContinue | ForEach-Object {
        Remove-Item -Recurse -Force $_.FullName
    }
}
Get-ChildItem $src -Filter "$name-*.vsix" -ErrorAction SilentlyContinue | Where-Object { $_.FullName -ne $vsixPath } | ForEach-Object {
    Remove-Item -Force $_.FullName
}

& code --install-extension $vsixPath --force
if ($LASTEXITCODE -ne 0) {
    throw "code --install-extension failed with exit code $LASTEXITCODE"
}

Write-Host "[OK] Registered Braiter extension in VS Code."
