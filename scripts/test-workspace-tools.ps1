# Dot-sourced only by the disposable four-window integration fixture. Keep all
# state changes behind the public daemon API, with native frame assertions.
function Wait-WorkspaceLayout {
    Assert-Placements
    Wait-Until -Description 'workspace handoff settles' -Condition {
        $handoff = (Invoke-Moon query stats).workspace_handoff
        !$handoff.pending -and !$handoff.retry
    }
}

function Get-WorkspaceTarget($Catalog, [long]$Window) {
    Assert-HelperIdentity $Window
    $matchesById = @($Catalog.windows | Where-Object { [long]$_.id -eq $Window })
    if ($matchesById.Count -ne 1) { throw 'Expected one entry for the helper in the desktop catalog.' }
    $item = $matchesById[0]
    return @{id=$item.id;process_id=$item.process_id;process_birth=$item.process_birth}
}

function Test-WorkspaceDrop([long]$Source,[long]$Destination,[string]$Zone) {
    $before = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $catalog = Invoke-Moon query desktop
    $request = @{
        version=1; id='drop'; method='tile-drop'; generation=$catalog.generation; revision=$catalog.revision
        source=(Get-WorkspaceTarget $catalog $Source)
        target=(Get-WorkspaceTarget $catalog $Destination)
        zone=$Zone; preview=$true
    }
    $predicted = Invoke-PublicRequest $request
    if (!$predicted.ok -or $predicted.revision -ne [long]$catalog.revision) { throw "Invalid $Zone drop preview. $($predicted.error)" }
    if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
        throw 'Preview changed the committed layout.'
    }
    Assert-Placements
    $request.preview = $false
    $committed = Invoke-PublicRequest $request
    if (!$committed.ok) { throw "Could not apply the previewed drop. $($committed.error)" }
    Wait-WorkspaceLayout
    $landed = @(Invoke-Moon query windows | Where-Object { $_.id -eq $Source })
    foreach ($field in @('x','y','width','height')) {
        if ($landed.Count -ne 1 -or $landed[0].rect.$field -ne $predicted.result.rect.$field) {
            throw "The live $Zone placement differs from the preview."
        }
    }
    if ((Invoke-PublicRequest $request).ok) { throw 'A drop using the stale revision was accepted twice.' }
    $null = Invoke-Moon undo
    Wait-WorkspaceLayout
    if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
        throw "Undo did not restore all four slots after the $Zone drop."
    }
}

function Test-WorkspaceTools {
    Wait-WorkspaceLayout
    $tiles = @(Invoke-Moon query windows | Sort-Object { $_.rect.x })
    if ($tiles.Count -ne 4) { throw 'Expected exactly four owned workspace tiles.' }
    foreach ($tile in $tiles) { Assert-HelperIdentity $tile.id }
    $a = [long]$tiles[0].id
    $b = [long]$tiles[1].id
    $c = [long]$tiles[2].id
    $d = [long]$tiles[3].id

    $null = Invoke-Moon window $b focus
    Wait-Until -Description 'logical focus on second tile' -Condition { (Invoke-Moon query world).focused -eq $b }
    $null = Invoke-Moon focus next
    Wait-Until -Description 'next tile in layout order' -Condition { (Invoke-Moon query world).focused -eq $c }
    $null = Invoke-Moon focus previous
    Wait-Until -Description 'previous tile in layout order' -Condition { (Invoke-Moon query world).focused -eq $b }
    $null = Invoke-Moon resize width '+5%'
    Wait-WorkspaceLayout
    $unequal = Invoke-Moon query windows | ForEach-Object { $_.rect.width } | Measure-Object -Maximum -Minimum
    if ($unequal.Maximum - $unequal.Minimum -le 2) { throw 'Fixture resize did not change the split.' }
    $null = Invoke-Moon balance
    Wait-WorkspaceLayout
    $sizes = Invoke-Moon query windows | ForEach-Object { $_.rect.width } | Measure-Object -Maximum -Minimum
    if ($sizes.Maximum - $sizes.Minimum -gt 2) { throw 'Balance left unequal tiles.' }
    Record-Pass 'workspace-local cycling and balance match the native layout'

    $report = Invoke-Moon query report
    if ($report.windows.Count -ne 4 -or $report.mismatches -ne 0 -or $report.unavailable -ne 0 -or $report.switch_pending) {
        throw 'Diagnostic report did not confirm the four settled windows.'
    }
    if (($report | ConvertTo-Json -Depth 16) -match 'MoonTestWindow|moon test window|testwin|config with spaces') { throw 'Report leaked helper metadata.' }
    $live = Invoke-Moon explain
    # The first admission seeds app history even within one discovery pass.
    $sources = @($live.windows | Where-Object { $_.app -ieq 'testwin' -and $_.placement.initial_workspace -eq 1 } |
        ForEach-Object { $_.placement.workspace_source } | Sort-Object)
    if (($sources -join ',') -ne 'active-workspace,app-history,app-history,app-history') {
        throw 'Live explanation is missing the workspace placement source.'
    }
    Record-Pass 'redacted report and live placement explanation for all owned windows'
    Test-WorkspaceDrop $b $c 'center'
    Test-WorkspaceDrop $b $c 'bottom'
    Record-Pass 'swap and split previews match frame placement, reject stale edits and support Undo'
    Test-WorkspaceDrag
    Wait-WorkspaceLayout

    foreach ($id in @($b,$c,$d)) {
        $null = Invoke-Moon window $id move-to-workspace 2
        Wait-WorkspaceLayout
    }
    $alone = @(Invoke-Moon query windows | Where-Object visible)
    $entry = Invoke-Moon query desktop | Select-Object -ExpandProperty windows | Where-Object { [long]$_.id -eq $a }
    $monitor = Invoke-Moon query monitors | Where-Object { [string]$_.id -eq $entry.monitor_id }
    $area = $monitor.work_area
    if ($alone.Count -ne 1 -or $alone[0].id -ne $a -or $alone[0].rect.width -gt [Math]::Ceiling(400 * $monitor.scale) -or
        [Math]::Abs(2 * ($alone[0].rect.x - $area.x) + $alone[0].rect.width - $area.width) -gt 2) {
        throw 'Single-window width or center did not match its display.'
    }
    Record-Pass 'single-window width cap centers the last tile and hides three siblings'

    $null = Invoke-Moon window $a pin
    Wait-WorkspaceLayout
    $null = Invoke-Moon workspace 2
    Wait-WorkspaceLayout
    $catalog = Invoke-Moon query desktop
    if (@($catalog.windows | Where-Object { [long]$_.id -eq $a -and $_.state.pinned -and $_.state.visible }).Count -ne 1) {
        throw 'The pinned window was lost when switching workspaces.'
    }
    $null = Invoke-Moon window $b scratchpad-stash
    Wait-WorkspaceLayout
    $null = Invoke-Moon workspace 1
    Wait-WorkspaceLayout
    $null = Invoke-Moon window $b scratchpad-show
    Wait-WorkspaceLayout
    $visible = @(Invoke-Moon query windows | Where-Object visible)
    if ($visible.Count -ne 2 -or $visible.id -notcontains $a -or $visible.id -notcontains $b) {
        throw 'Showing a scratchpad changed the visibility of its peers.'
    }
    $null = Invoke-Moon workspace 2
    Wait-WorkspaceLayout
    $catalog = Invoke-Moon query desktop
    if (@($catalog.windows | Where-Object { [long]$_.id -eq $b -and $_.state.scratchpad -and !$_.state.scratchpad_shown -and !$_.state.visible }).Count -ne 1) {
        throw 'The scratchpad window did not return to hidden state.'
    }
    Record-Pass 'pinned and scratchpad windows follow their expected visibility on both pages'
}

# Run after verifying restoration of all four helpers. Only one instance of
# this app can participate in a remembered placement, including across pages.
function Test-RememberedPlacement {
    $placementConfig = Join-Path $testDirectory 'placement-test.toml'
    Copy-Item -LiteralPath $configFile -Destination $placementConfig
    $helperStart.Arguments = '1'
    $savedFrame = $null
    foreach ($stage in @('remember','recall','forgotten')) {
        foreach ($handle in [MoonIntegrationNative]::Windows([uint32]$helper.Id)) {
            Assert-HelperIdentity $handle
            if (![MoonIntegrationNative]::PostMessageW([IntPtr]$handle,0x10,0,0)) {
                throw 'Could not close an owned test window.'
            }
        }
        if (!$helper.WaitForExit(5000)) { throw 'The previous helper did not exit.' }
        Wait-Until -Description 'previous test daemon and watchdog have exited' -Condition {
            @(Get-Process -Name moon -ErrorAction SilentlyContinue).Count -eq 0
        }
        $script:helper = [Diagnostics.Process]::Start($helperStart)
        Wait-Until -Description 'one new helper opens' -Condition {
            @([MoonIntegrationNative]::Windows([uint32]$helper.Id)).Count -eq 1
        }
        $handle = [MoonIntegrationNative]::Windows([uint32]$helper.Id)[0]
        $originals[[string]$handle] = [MoonIntegrationNative]::Frame($handle)
        Assert-HelperIdentity $handle
        $instance = Invoke-Moon -TimeoutSeconds 20 start --background --only testwin --no-hook --config $placementConfig
        $script:ownedDaemon = [int]$instance.process_id
        Wait-Until -Description 'new session admits the single helper' -Condition { (Invoke-Moon query stats).managed_windows -eq 1 }
        Wait-WorkspaceLayout
        $catalog = Invoke-Moon query desktop
        $item = @($catalog.windows)[0]
        if ([long]$item.id -ne $handle -or !$item.state.visible) { throw 'The only managed helper was not visible.' }
        if ($stage -eq 'remember') {
            $null = Invoke-Moon window $handle float
            Wait-WorkspaceLayout
            $savedFrame = [MoonIntegrationNative]::Frame($handle)
            $null = Invoke-Moon window $handle remember-placement
        } elseif ($stage -eq 'recall') {
            $frame = [MoonIntegrationNative]::Frame($handle)
            if (!$item.state.floating -or $item.placement.mode_source -ne 'remembered' -or
                ($frame.Right - $frame.Left) -ne ($savedFrame.Right - $savedFrame.Left) -or
                ($frame.Bottom - $frame.Top) -ne ($savedFrame.Bottom - $savedFrame.Top)) {
                throw 'The saved floating size did not survive a new daemon and app process.'
            }
            $null = Invoke-Moon window $handle forget-placement
        } elseif ($item.state.floating -or $item.placement.mode_source -ne 'tiled') {
            throw 'The forgotten placement was used on the next launch.'
        }
        $null = Invoke-Moon exit
        Wait-Until -Description 'the relaunched helper returns to its original frame' -Condition { Test-OriginalsRestored }
        $script:ownedDaemon = $null
    }
    Record-Pass 'saved floating size survives app and daemon restart, forgetting restores tiling, each exit restores the original frame'
}
