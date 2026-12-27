# This guard is for CI-only machine preparation. Local desktop tests must use
# their own disposable session and the integration scripts directly.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows' -or
    $env:MOON_TEST_RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    !$env:RUNNER_TEMP -or ![Environment]::UserInteractive -or
    [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    throw 'Desktop preparation requires an interactive GitHub-hosted Windows VM.'
}
if (Get-Process -Name moon,testwin -ErrorAction SilentlyContinue) {
    throw 'Refusing to prepare a runner with existing Moon processes.'
}
