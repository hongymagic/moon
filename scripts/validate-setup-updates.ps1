# Shared assertions for the two clean-runner setup tests.
function Assert-MoonSetupUpdates([string]$Directory, [string]$Registration, [string]$Version,
                                 [switch]$Protected, [switch]$Absent) {
    $name = if ($Protected) { 'Machine' } else { [Security.Principal.WindowsIdentity]::GetCurrent().User.Value }
    $updater = Join-Path $Directory 'MoonUpdate.exe'
    $tasks = @(Get-ScheduledTask -TaskPath '\' | Where-Object TaskName -eq "MoonWM.Update.$name")
    if ($Absent) {
        if ($tasks.Count -or (Test-Path -LiteralPath $updater)) { throw 'Setup left a Moon update task or executable.' }
        return
    }
    if (!(Test-Path -LiteralPath $updater -PathType Leaf)) { throw 'Missing Moon update executable.' }
    $sequence = if ($env:MOON_UPDATE_SEQUENCE) { $env:MOON_UPDATE_SEQUENCE } else { '0' }
    $architecture = if ((Get-MoonNativeWindowsTarget) -eq 'aarch64-pc-windows-msvc') { 'arm64' } else { 'x64' }
    $expected = @{
        UpdateVersion=$Version; UpdateCommit=[string]$env:MOON_UPDATE_COMMIT; UpdateArchitecture=$architecture
        UpdateSequence=$sequence; UpdateFloor=$sequence
    }
    $key = Get-Item -LiteralPath $Registration
    try {
        foreach ($value in $expected.Keys) {
            if ($key.GetValueKind($value) -ne [Microsoft.Win32.RegistryValueKind]::String -or
                $key.GetValue($value) -cne $expected[$value]) { throw "Incorrect Moon update registration: $value" }
        }
        if ($key.GetValue('PendingUpdate') -or $key.GetSubKeyNames() -contains 'LiveUpgrade' -or
            (Test-Path -LiteralPath (Join-Path $Directory '.moon-previous'))) { throw 'Setup left an unfinished upgrade.' }
    } finally { $key.Dispose() }
    if ($sequence -eq '0') {
        if ($tasks.Count) { throw 'A development build scheduled updates.' }
        return
    }
    if ($tasks.Count -ne 1) { throw 'Missing Moon update task.' }
    $task = $tasks[0]
    $logon = if ($Protected) { 'ServiceAccount' } else { 'Interactive' }
    if ($task.Principal.LogonType -ne $logon -or $task.Actions.Count -ne 1 -or
        $task.Actions[0].Execute -ine $updater -or $task.Actions[0].Arguments -cne 'check' -or
        $task.Actions[0].WorkingDirectory -ine $Directory -or !$task.Settings.Enabled -or
        $task.Triggers.Count -ne 1 -or $task.Triggers[0].Repetition.Interval -ne 'PT15M') {
        throw 'Incorrect scheduled task identity, command or interval.'
    }
}
