# Dot-sourced by the hosted four-window fixture in integration.ps1.
function Assert-SwappedDpi([long]$Source,[long]$Target,[int]$SourceDpi,[int]$TargetDpi) {
    foreach ($id in $Source,$Target) { Assert-HelperIdentity $id }
    $a = [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$Source)
    $b = [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$Target)
    if ($a -ne $SourceDpi -or $b -ne $TargetDpi) {
        throw "Expected native DPI $SourceDpi/$TargetDpi, observed $a/$b."
    }
}

function Test-MonitorTransfer([long]$Window, $From, $To) {
    $direction = if ($From.bounds.x + $From.bounds.width -le $To.bounds.x) { 'right' }
        elseif ($To.bounds.x + $To.bounds.width -le $From.bounds.x) { 'left' }
        elseif ($From.bounds.y -lt $To.bounds.y) { 'down' } else { 'up' }
    Focus-EffectWindow $Window
    $null = Invoke-Moon move-to-monitor $direction
    Wait-WorkspaceLayout
    $area = $To.work_area
    $cursor = [MoonWorkspaceDrag]::Cursor()
    $monitor = (Invoke-Moon query world).active_monitor
    if ($monitor -ne $To.id -or [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -ne $Window -or
        [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$Window) -ne [int]($To.scale * 96) -or
        $cursor.X -ne $area.x + [Math]::Floor($area.width / 2) -or
        $cursor.Y -ne $area.y + [Math]::Floor($area.height / 2)) {
        throw "Monitor transfer $direction lost the expected display, cursor center, DPI or focus."
    }
    Record-Pass "move-to-monitor $direction preserves focus and centers the pointer in physical pixels"
}

function Test-MixedDpi {
    Wait-WorkspaceLayout
    $monitors = @(Invoke-Moon query monitors | Sort-Object scale)
    Write-Host ($monitors | Select-Object bounds,work_area,scale | ConvertTo-Json -Depth 3 -Compress)
    if ($monitors.Count -ne 2 -or $monitors[0].scale -le 0 -or $monitors[0].scale -eq $monitors[1].scale) {
        throw 'Windows must expose two extended displays at different effective scales.'
    }
    $catalog = Invoke-Moon query desktop
    $active = @($catalog.workspaces | Where-Object active)
    if ($active.Count -ne 2 -or $catalog.windows.Count -ne 4 -or $originalDpi.Count -ne 4 -or
        $originalDpi.Values -contains 0) { throw 'Expected two active workspaces and four live DPI-aware windows.' }
    $ids = @($catalog.windows | Sort-Object id | ForEach-Object { [long]$_.id })
    foreach ($id in $ids) { Assert-HelperIdentity $id }
    $low, $high = $monitors
    $lowDpi = [int]($low.scale * 96)
    $highDpi = [int]($high.scale * 96)
    $lowWorkspace = @($active | Where-Object monitor_id -eq ([string]$low.id))
    $highWorkspace = @($active | Where-Object monitor_id -eq ([string]$high.id))
    if ($lowWorkspace.Count -ne 1 -or $highWorkspace.Count -ne 1) { throw 'Missing active display assignment.' }

    # Form a 3+1 layout, then 1+3. Check both the scaled width and the
    # physical center using DWM bounds, independently of the planned tiles.
    foreach ($monitor in $high,$low) {
        $alone = if ($monitor.id -eq $high.id) { $ids[0] } else { $ids[3] }
        foreach ($id in $ids) {
            $onHigh = ($id -eq $alone) -eq ($monitor.id -eq $high.id)
            $workspace = if ($onHigh) { $highWorkspace[0] } else { $lowWorkspace[0] }
            $live = (Invoke-Moon query desktop).windows | Where-Object id -eq ([string]$id)
            if ($live.workspace -ne $workspace.name) {
                $null = Invoke-Moon window $id move-to-workspace $workspace.name
                Wait-WorkspaceLayout
            }
        }
        $frame = [MoonIntegrationNative]::Frame($alone)
        $area = $monitor.work_area
        $dpi = [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$alone)
        if ($dpi -ne [int]($monitor.scale * 96) -or
            [Math]::Abs($frame.Right - $frame.Left - [Math]::Round(400 * $monitor.scale)) -gt 1 -or
            [Math]::Abs($frame.Left + $frame.Right - 2 * $area.x - $area.width) -gt 2) {
            throw "Unexpected lone tile at $dpi DPI. Bounds $($frame.Left)..$($frame.Right)."
        }
        Record-Pass "centered single-window width at $dpi DPI"
    }

    $null = Invoke-Moon window $ids[2] move-to-workspace $lowWorkspace[0].name
    Wait-WorkspaceLayout
    Assert-SwappedDpi $ids[0] $ids[3] $highDpi $lowDpi
    Assert-SwappedDpi $ids[1] $ids[2] $highDpi $lowDpi
    if (@($ids | Where-Object {
        $originalDpi[$_] -ne [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$_)
    }).Count -lt 2) { throw 'Expected at least two helpers to change DPI before exit.' }
    $results.Add([pscustomobject]@{
        name='four native window DPI readings match both Moon display scales'
        passed=$true; revision=$env:GITHUB_SHA; architecture=$env:MOON_ARCH
        dpi=@($lowDpi,$highDpi); displays=@($monitors | Select-Object bounds,work_area,scale)
    })
    Test-WorkspaceDrop $ids[3] $ids[0] 'bottom'
    Record-Pass 'cross-display split preview, native frames, stale edit rejection and Undo'
    # Establish owned foreground through the monitor commands before
    # testing pointer input. The drag path itself never clicks to activate.
    Initialize-WorkspaceDrag
    Test-MonitorTransfer $ids[2] $low $high
    Test-MonitorTransfer $ids[2] $high $low
    Assert-SwappedDpi $ids[1] $ids[2] $highDpi $lowDpi
    # A title-bar grab is near the left edge of the source. Aim at the
    # leftmost low-DPI tile so the high-DPI frame can cross the seam.
    $left = Invoke-Moon query windows | Where-Object { $_.id -in $ids[2..3] } |
        Sort-Object { $_.rect.x } | Select-Object -First 1
    Test-WorkspaceDrag $left.id $ids[1]
    Test-WorkspaceDrag $ids[1] $left.id
}
