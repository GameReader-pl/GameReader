[CmdletBinding()]
param([ValidateSet('all', 'backend', 'frontend')] [string] $Project = 'all', [string] $ScannerUrl = 'http://host.docker.internal:9010', [switch] $UseExistingReports)

$ErrorActionPreference = 'Stop'
if (-not $env:SONAR_TOKEN) { throw 'Set SONAR_TOKEN before running the local scan.' }
$projectRoot = Split-Path $PSScriptRoot -Parent
Push-Location $projectRoot
try {
    New-Item -ItemType Directory -Force .sonar | Out-Null
    $reportFailures = @()
    if (-not $UseExistingReports) {
        if ($Project -in 'all', 'frontend') {
        if (-not (Test-Path .sonar/node_modules/eslint-plugin-sonarjs/package.json)) {
            npm install --prefix .sonar --no-save --package-lock=false eslint-plugin-sonarjs@4.2.2
            if ($LASTEXITCODE -ne 0) { throw 'SonarJS installation failed.' }
        }
        @"
import base from "../eslint.config.js";
import sonarjs from "eslint-plugin-sonarjs";
export default [
  ...base,
  {
    files: ["**/*.{js,ts,svelte}"],
    plugins: { sonarjs },
    rules: sonarjs.configs.recommended.rules,
  },
];
"@ | Set-Content .sonar/eslint.config.mjs -Encoding utf8
        node node_modules/eslint/bin/eslint.js src --config .sonar/eslint.config.mjs --format json --output-file .sonar/eslint.json
        if ($LASTEXITCODE -gt 1) { throw 'ESLint could not complete.' }
        $eslintFiles = Get-Content .sonar/eslint.json -Raw | ConvertFrom-Json
        if (($eslintFiles | Measure-Object -Property fatalErrorCount -Sum).Sum -gt 0) {
            throw 'ESLint reported parser errors; resolve these before scanning.'
        }
        $issues = @(foreach ($file in $eslintFiles) {
            foreach ($message in $file.messages) {
                if (-not $message.line) { continue }
                @{
                    engineId = 'eslint'
                    ruleId = $message.ruleId
                    severity = $(if ($message.severity -eq 2) { 'MAJOR' } else { 'MINOR' })
                    type = 'CODE_SMELL'
                    primaryLocation = @{
                        message = $message.message
                        filePath = [IO.Path]::GetRelativePath($projectRoot, $file.filePath).Replace('\', '/')
                        textRange = @{ startLine = $message.line }
                    }
                }
            }
        })
        $rules = @($issues | Group-Object ruleId | ForEach-Object {
            @{
                id = $_.Name
                name = $_.Name
                description = 'Reported by the configured Svelte-aware ESLint and SonarJS rules.'
                engineId = 'eslint'
                cleanCodeAttribute = 'CONVENTIONAL'
                type = 'CODE_SMELL'
                severity = 'MAJOR'
                impacts = @(@{ softwareQuality = 'MAINTAINABILITY'; severity = 'MEDIUM' })
            }
        })
        $reportIssues = @($issues | ForEach-Object {
            @{ ruleId = $_.ruleId; primaryLocation = $_.primaryLocation }
        })
        @{ rules = $rules; issues = $reportIssues } | ConvertTo-Json -Depth 8 | Set-Content .sonar/eslint-sonar.json -Encoding utf8
        $frontendCoverageStarted = Get-Date
        bun run test:coverage 1> .sonar/frontend-coverage.log 2>&1
        if ($LASTEXITCODE -ne 0) {
            $reportFailures += 'frontend-tests-or-coverage'
            Write-Warning 'Frontend tests or coverage gate failed; see .sonar/frontend-coverage.log.'
        }
        if (-not (Test-Path coverage/lcov.info) -or (Get-Item coverage/lcov.info).LastWriteTime -lt $frontendCoverageStarted) { throw 'Frontend coverage was not regenerated.' }
        & ./bin/sonar-coverage.ps1 -InputLcov coverage/lcov.info -OutputLcov .sonar/frontend-coverage.lcov -OutputGeneric .sonar/frontend-coverage.xml
        }
        if ($Project -in 'all', 'backend') {
        if (-not (Test-Path target/hook-resources/hook)) {
            cargo run -p xtask -- build-hook 1> .sonar/hook-build.log 2>&1
            if ($LASTEXITCODE -ne 0) { throw 'Hook resource preparation failed; see .sonar/hook-build.log.' }
        }
        cargo clippy --workspace --all-targets --message-format=json 1> .sonar/clippy.json 2> .sonar/clippy.log
        if ($LASTEXITCODE -ne 0) {
            Write-Warning 'Clippy exited with errors; imported findings may be incomplete. See .sonar/clippy.log.'
        }
        $coveragePackages = @('gr-core', 'gr-db', 'gr-library', 'gr-session', 'gr-repository', 'gr-tauri', 'gr-devtools', 'gr-rapidfuzz', 'gr-logging', 'gr-audio', 'gr-opus', 'gr-hook-ipc', 'gr-hook-abi')
        $coveragePackageArgs = $coveragePackages | ForEach-Object { '-p', $_ }
        $coverageIgnore = 'gr-tauri[/\\]src[/\\](bindings|lib|main|tray|main_window|mem_diag|shortcuts|sfx|overlay_rois)\.rs|gr-tauri[/\\]src[/\\]commands[/\\](overlay|capture_target|capture_target_thumbnails)\.rs|gr-tauri[/\\]src[/\\]commands[/\\]dev_preview[/\\](capture|engine|ocr_preview|roi_preview)\.rs|gr-logging[/\\]src[/\\](crash|lib)\.rs|gr-audio[/\\]src[/\\](engine|audio_thread)\.rs'
        cargo llvm-cov @coveragePackageArgs --ignore-filename-regex $coverageIgnore --lcov --output-path .sonar/backend-coverage-raw.lcov 1> .sonar/backend-coverage.log 2>&1
        if ($LASTEXITCODE -ne 0) { throw 'Backend coverage could not complete; see .sonar/backend-coverage.log.' }
        & ./bin/sonar-coverage.ps1 -InputLcov .sonar/backend-coverage-raw.lcov -OutputLcov .sonar/backend-coverage.lcov
        }
    }
    $requiredReports = @()
    if ($Project -in 'all', 'backend') { $requiredReports += '.sonar/clippy.json', '.sonar/backend-coverage.lcov' }
    if ($Project -in 'all', 'frontend') { $requiredReports += '.sonar/eslint-sonar.json', '.sonar/frontend-coverage.xml' }
    foreach ($report in $requiredReports) {
        if (-not (Test-Path $report)) { throw "Missing scan report: $report" }
    }
    # The Rust analyzer miscalculates comment offsets for CRLF input. Normalize
    # only the ignored scan snapshot; the application checkout stays untouched.
    $scanRoot = Join-Path $projectRoot '.sonar/sources'
    $scanRoot = [IO.Path]::GetFullPath($scanRoot)
    if ($scanRoot -ne [IO.Path]::GetFullPath((Join-Path $projectRoot '.sonar/sources'))) { throw 'Invalid scan snapshot path.' }
    if (Test-Path $scanRoot) { Remove-Item -LiteralPath $scanRoot -Recurse -Force }
    New-Item -ItemType Directory -Force $scanRoot | Out-Null
    $scanFiles = @(rg --files src crates tests -g '!target' -g '!gen' -g '*.rs' -g '*.ts' -g '*.js' -g '*.svelte' -g '*.css' -g '*.html' -g '*.json' -g '*.toml')
    $scanFiles += @('sonar-project.properties', 'tsconfig.json', 'package.json', 'Cargo.toml', '.gitignore', 'sonar-backend.properties')
    foreach ($relativeFile in $scanFiles) {
        $destination = Join-Path $scanRoot $relativeFile
        New-Item -ItemType Directory -Force (Split-Path $destination -Parent) | Out-Null
        $sourceText = [IO.File]::ReadAllText((Join-Path $projectRoot $relativeFile))
        [IO.File]::WriteAllText($destination, $sourceText.Replace("`r`n", "`n"), [Text.UTF8Encoding]::new($false))
    }
    foreach ($mountDirectory in @('node_modules', '.svelte-kit', '.git')) {
        New-Item -ItemType Directory -Force (Join-Path $scanRoot $mountDirectory) | Out-Null
    }
    $projects = $(if ($Project -eq 'all') { @('backend', 'frontend') } else { @($Project) })
    $scanFailures = @()
    foreach ($scope in $projects) {
        $settingsFile = $(if ($scope -eq 'backend') { 'sonar-backend.properties' } else { 'sonar-project.properties' })
        $reportArgs = $(if ($scope -eq 'backend') {
            @('-Dsonar.rust.clippyReport.reportPaths=/reports/clippy.json', '-Dsonar.rust.lcov.reportPaths=/reports/backend-coverage.lcov')
        } else {
            @('-Dsonar.externalIssuesReportPaths=/reports/eslint-sonar.json', '-Dsonar.coverageReportPaths=/reports/frontend-coverage.xml')
        })
        Write-Output "Scanning gr2-$scope with coverage."
        docker run --rm --mount "type=bind,source=$scanRoot,target=/usr/src,readonly" --mount "type=bind,source=$projectRoot\.sonar,target=/reports" --mount "type=bind,source=$projectRoot\node_modules,target=/usr/src/node_modules,readonly" --mount "type=bind,source=$projectRoot\.svelte-kit,target=/usr/src/.svelte-kit,readonly" --mount "type=bind,source=$projectRoot\.git,target=/usr/src/.git,readonly" --volume local-code-quality-scanner-cache:/opt/sonar-scanner/.sonar -e SONAR_TOKEN sonarsource/sonar-scanner-cli@sha256:a3f4215076706c95a17a68c19322ee916e40a3acd081a8c1a1e839e0194afa57 `
            "-Dproject.settings=/usr/src/$settingsFile" "-Dsonar.host.url=$ScannerUrl" '-Dsonar.working.directory=/tmp/.scannerwork' `
            "-Dsonar.scanner.metadataFilePath=/reports/$scope-report-task.txt" '-Dsonar.qualitygate.wait=true' @reportArgs
        if ($LASTEXITCODE -ne 0) { $scanFailures += "gr2-$scope" }
    }
    if ($scanFailures.Count -or $reportFailures.Count) { throw "Scan, quality gate or test failures: $(($scanFailures + $reportFailures) -join ', ')." }
} finally {
    Pop-Location
}


