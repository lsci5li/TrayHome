$ErrorActionPreference = 'Stop'
$release = 'target/x86_64-pc-windows-msvc/release'
$zip = 'TrayHome-win-x64.zip'
$files = 'trayhome.exe', 'trayhome_shell.dll'
$paths = foreach ($name in $files) {
    (Get-Item -LiteralPath "$release/$name").FullName
}
Compress-Archive -LiteralPath $paths -DestinationPath $zip -Force
$archive = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $zip).Path)
try {
    if (Compare-Object $files $archive.Entries.FullName) {
        throw 'Unexpected ZIP contents'
    }
} finally {
    $archive.Dispose()
}
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $zip" | Set-Content -LiteralPath SHA256SUMS.txt -Encoding ascii
