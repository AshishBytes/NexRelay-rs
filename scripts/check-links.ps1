[CmdletBinding()]
param(
    [string]$RepoRoot = ''
)

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($RepoRoot)) {
    $scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
    $RepoRoot = (Resolve-Path (Join-Path $scriptDir '..')).Path
}

$markdownFiles = Get-ChildItem -Path $RepoRoot -Filter '*.md' -Recurse -File | Where-Object {
    $_.FullName -notmatch '([\\/])(\.git|target|\.gradle|build|\.demo)([\\/]|$)'
}

$failures = [System.Collections.Generic.List[string]]::new()
$checkedCount = 0

foreach ($file in $markdownFiles) {
    $raw = Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8
    if ([string]::IsNullOrEmpty($raw)) {
        continue
    }

    # Strip fenced code blocks and inline code spans before matching links/images.
    $sanitized = [regex]::Replace($raw, '(?ms)^```.*?^```', '')
    $sanitized = [regex]::Replace($sanitized, '`[^`\r\n]+`', '')

    $candidates = [System.Collections.Generic.List[string]]::new()

    foreach ($m in [regex]::Matches($sanitized, '!?\[[^\]]*\]\(([^)\s]+)(?:\s+["''][^"'']*["''])?\)')) {
        $candidates.Add($m.Groups[1].Value.Trim())
    }
    foreach ($m in [regex]::Matches($sanitized, '(?m)^\s*\[[^\]]+\]:\s*([^\s<>]+)')) {
        $candidates.Add($m.Groups[1].Value.Trim())
    }
    foreach ($m in [regex]::Matches($sanitized, '(?:src|href)\s*=\s*["'']([^"'']+)["'']')) {
        $candidates.Add($m.Groups[1].Value.Trim())
    }

    foreach ($target in $candidates) {
        if ($target -match '^(https?://|mailto:|tel:|data:|#)') {
            continue
        }
        $pathPart = ($target -split '#', 2)[0]
        $pathPart = ($pathPart -split '\?', 2)[0]
        if ([string]::IsNullOrWhiteSpace($pathPart)) {
            continue
        }

        $checkedCount++
        $resolved = if ($pathPart.StartsWith('/')) {
            Join-Path $RepoRoot ($pathPart.TrimStart('/'))
        } else {
            Join-Path $file.DirectoryName $pathPart
        }

        if (-not (Test-Path -LiteralPath $resolved)) {
            $relFile = $file.FullName.Substring($RepoRoot.Length).TrimStart('\', '/')
            $failures.Add("$relFile -> $target (missing: $resolved)")
        }
    }
}

if ($failures.Count -gt 0) {
    Write-Error ("Broken relative links/images found:`n - " + ($failures -join "`n - "))
    exit 1
}

Write-Host "Checked $checkedCount relative links/images across $($markdownFiles.Count) markdown files: all resolved."
