# Continue the disposable workspace fixture after its four restored windows
# have been verified. Keep --only testwin and the fixture's temporary config.
function Close-PlacementHelper {
    if ($helper.HasExited -or ![string]::Equals($helper.Path,$TestwinPath,[StringComparison]::OrdinalIgnoreCase)) {
        throw 'Expected the owned testwin process.'
    }
    foreach ($handle in [MoonIntegrationNative]::Windows([uint32]$helper.Id)) {
        if ([MoonIntegrationNative]::Owner($handle) -ne $helper.Id -or
            ![MoonIntegrationNative]::PostMessageW([IntPtr]$handle,0x10,[IntPtr]::Zero,[IntPtr]::Zero)) {
            throw 'Could not close the owned test window.'
        }
    }
    if (!$helper.WaitForExit(5000)) { throw 'The owned helper stayed open.' }
    if ($ownedDaemon) {
        Wait-Until -Description 'closed helper leaves the catalog' -Condition { (Invoke-Moon query stats).managed_windows -eq 0 }
    }
}

function Wait-PlacementShutdown {
    Wait-Until -Description 'fixture manager and watchdog have exited' -Condition {
        $daemon.HasExited -and !(Test-Path $journalFile) -and @(Get-Process -Name moon -ErrorAction SilentlyContinue).Count -eq 0
    }
}

Wait-PlacementShutdown
Close-PlacementHelper
$helperStart.Arguments = '1'
foreach ($stage in @('save','recall','forgotten')) {
    if ($stage -ne 'forgotten') {
        $background = Invoke-Moon -TimeoutSeconds 20 start --background --only testwin --no-hook --config $configFile
        $ownedDaemon = [int]$background.process_id
        $daemon = [Diagnostics.Process]::GetProcessById($ownedDaemon)
        if (!$background.ready -or $daemon.HasExited) { throw 'Placement manager failed to start.' }
    }
    $helper = [Diagnostics.Process]::Start($helperStart)
    Wait-Until -Description "one owned window ($stage)" -Condition {
        $windows = @((Invoke-Moon query desktop).windows)
        $windows.Count -eq 1 -and [int]$windows[0].process_id -eq $helper.Id
    }
    $entry = (Invoke-Moon query desktop).windows[0]
    $id = [long]$entry.id
    if ([MoonIntegrationNative]::Owner($id) -ne $helper.Id) { throw 'Helper ownership changed.' }
    if ($stage -eq 'save') {
        $null = Invoke-Moon -Words @('window',[string]$id,'move-to-workspace','3','--follow')
        Wait-WorkspaceLayout
        $null = Invoke-Moon window $id float
        Wait-WorkspaceLayout
        if ([MoonIntegrationNative]::Owner($id) -ne $helper.Id -or
            ![MoonIntegrationNative]::SetWindowPos([IntPtr]$id,[IntPtr]::Zero,0,0,491,319,0x16)) {
            throw 'Could not resize the owned float.'
        }
        $frame = [MoonIntegrationNative]::Frame($id)
        $savedWidth = $frame.Right - $frame.Left
        $savedHeight = $frame.Bottom - $frame.Top
        Wait-Until -Description 'Moon observes the new floating dimensions' -Condition {
            $item = (Invoke-Moon query desktop).windows[0]
            $item.state.floating -and $item.rect.width -eq $savedWidth -and $item.rect.height -eq $savedHeight
        }
        $null = Invoke-Moon window $id remember-placement
        $file = [IO.Path]::ChangeExtension($configFile,'app-placements-v1.json')
        if ([IO.File]::ReadAllText($file) -match 'moon test window|\.exe|config with spaces|process_id') {
            throw 'App placement included private metadata.'
        }
    } else {
        if ($entry.workspace -ne '3') { throw "Placement $stage changed ordinary workspace routing." }
        $null = Invoke-Moon workspace 3
        Wait-WorkspaceLayout
        if ($stage -eq 'recall') {
            $frame = [MoonIntegrationNative]::Frame($id)
            if (!$entry.state.floating -or $entry.placement.mode_source -ne 'saved-placement' -or
                ($frame.Right-$frame.Left) -ne $savedWidth -or ($frame.Bottom-$frame.Top) -ne $savedHeight) {
                throw 'The restarted manager did not restore the saved floating size.'
            }
            $null = Invoke-Moon window $id forget-placement
        } elseif ($entry.state.floating -or $entry.placement.mode_source -ne 'tiled') {
            throw 'The forgotten size was applied again.'
        }
    }
    Close-PlacementHelper
    if ($stage -ne 'recall') {
        $null = Invoke-Moon exit
        Wait-PlacementShutdown
        $ownedDaemon = $null
    }
}
Record-Pass 'app placement restores native floating size after a clean restart and Forget preserves workspace 3'
