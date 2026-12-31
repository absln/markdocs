# Pre-release EPUB gate: run the official W3C epubcheck against a MarkDocs book EPUB.
#
# Usage (PowerShell, from repo root):
#   scripts/epubcheck.ps1                            # check the sample EPUB built by export_demo
#                                                    # (same build_bundle(Target::Epub) code path as the app)
#   scripts/epubcheck.ps1 -Epub path\to\book.epub    # check a real book exported from the app
#
# Locating epubcheck (first hit wins):
#   1. -EpubcheckJar <path>            : a fat epubcheck.jar, OR the unpacked distribution
#                                        directory (epubcheck.jar + lib/*.jar), OR a wrapper
#                                        script/executable (epubcheck.bat / .exe / ...)
#   2. $env:EPUBCHECK_JAR              : same shapes as above
#   3. an "epubcheck" command on PATH  : called directly
#
# Install: https://github.com/w3c/epubcheck/releases
#          unpack the zip and point EPUBCHECK_JAR at the unpacked directory
#          (epubcheck 4.x/5.x needs Java 8+; java must be on PATH)
#
# Exit codes: 0 = clean pass (no errors, no warnings);
#             1/2 = epubcheck found errors / warnings -- do not ship;
#             90+ = setup failure (tool missing, sample build failed, ...).

param(
    [string]$Epub = "",
    [string]$EpubcheckJar = ""
)

$ErrorActionPreference = "Stop"

function Fail([string]$msg) {
    Write-Host "FAIL: $msg"
    exit 91
}

# --- repo root (this script lives in scripts/) ---
$repo = Split-Path -Parent $PSScriptRoot

# --- resolve the checker ---
# $checker is one of: "" | jar path (fat) | distribution dir | wrapper script/executable
$checker = $EpubcheckJar
if (-not $checker) { $checker = $env:EPUBCHECK_JAR }
if ($checker) {
    if (-not (Test-Path $checker)) { Fail "epubcheck not found at: $checker" }
} else {
    $cmd = Get-Command epubcheck -ErrorAction SilentlyContinue
    if (-not $cmd) {
        Write-Host "epubcheck not installed. Install it, then either:"
        Write-Host "  - set EPUBCHECK_JAR to the unpacked epubcheck distribution (directory), or"
        Write-Host "  - set EPUBCHECK_JAR to a fat epubcheck.jar, or"
        Write-Host "  - put an 'epubcheck' command on PATH, or"
        Write-Host "  - pass -EpubcheckJar <path>"
        Write-Host "Download: https://github.com/w3c/epubcheck/releases"
        exit 90
    }
    $checker = $cmd.Source
}

# --- resolve the epub ---
$tmp = $null
try {
    if ($Epub) {
        if (-not (Test-Path $Epub)) { Fail "EPUB not found: $Epub" }
        $epubPath = (Resolve-Path $Epub).Path
    } else {
        Write-Host "No -Epub given: building the sample EPUB via export_demo (same packaging code as the app)..."
        $tmp = Join-Path $env:TEMP ("markdocs-epubcheck-" + [guid]::NewGuid().ToString("N"))
        Push-Location $repo
        try {
            cargo run -q -p markdocs-core --example export_demo -- $tmp
            if ($LASTEXITCODE -ne 0) { Fail "export_demo failed (exit $LASTEXITCODE)" }
        } finally {
            Pop-Location
        }
        $sample = Get-ChildItem -Path $tmp -Recurse -Filter *.epub | Select-Object -First 1
        if (-not $sample) { Fail "export_demo produced no .epub" }
        $epubPath = $sample.FullName
    }

    # --- stage under an ASCII name ---
    # The book title (and thus the exported filename) is often non-ASCII, and the
    # PowerShell -> java argv handoff can mangle it depending on the console codepage.
    # epubcheck only cares about bytes, so hand it an ASCII-named copy.
    if (-not $tmp) {
        $tmp = Join-Path $env:TEMP ("markdocs-epubcheck-" + [guid]::NewGuid().ToString("N"))
    }
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    $staged = Join-Path $tmp "check.epub"
    Copy-Item $epubPath $staged -Force
    $epubPath = $staged

    # --- run the official checker ---
    Write-Host "Checking: $epubPath"
    $java = Get-Command java -ErrorAction SilentlyContinue
    if ($checker -like "*.jar") {
        # a single jar: works when it is the fat epubcheck.jar
        if (-not $java) { Fail "java not on PATH; epubcheck needs Java 8+. Install a JDK/JRE 8+." }
        & $java.Source -jar $checker $epubPath
    } elseif (Test-Path $checker -PathType Container) {
        # unpacked distribution (official zip / PyPI wheel layout):
        # its epubcheck.jar declares lib/*.jar in its manifest, so -jar is enough
        $inner = Join-Path $checker "epubcheck.jar"
        if (-not (Test-Path $inner)) { Fail "$checker is a directory but has no epubcheck.jar in it" }
        if (-not $java) { Fail "java not on PATH; epubcheck needs Java 8+. Install a JDK/JRE 8+." }
        & $java.Source -jar $inner $epubPath
    } else {
        # wrapper script / executable on PATH or given explicitly
        & $checker $epubPath
    }
    $code = $LASTEXITCODE

    if ($code -eq 0) {
        Write-Host "PASS: epubcheck reported no errors or warnings."
    } else {
        Write-Host ("FAIL: epubcheck exit code {0} (1 = errors, 2 = warnings). Do not ship this build." -f $code)
    }
    exit $code
} finally {
    if ($tmp -and (Test-Path $tmp)) { Remove-Item -Recurse -Force $tmp }
}
