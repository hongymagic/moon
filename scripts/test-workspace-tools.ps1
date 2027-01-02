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
    $allFrames = @(Invoke-Moon query windows)
    $landed = @($allFrames | Where-Object { $_.id -eq $Source })
    $returned = @($allFrames | Where-Object { $_.id -eq $Destination })
    foreach ($field in @('x','y','width','height')) {
        if ($landed.Count -ne 1 -or $landed[0].rect.$field -ne $predicted.result.rect.$field -or
            $committed.result.rect.$field -ne $predicted.result.rect.$field) {
            throw "The live $Zone placement differs from the preview."
        }
        if ($Zone -eq 'center' -and ($returned.Count -ne 1 -or
            $returned[0].rect.$field -ne $predicted.result.return_rect.$field -or
            $committed.result.return_rect.$field -ne $predicted.result.return_rect.$field)) {
            throw 'The other tile did not return to its predicted slot.'
        }
    }
    if ($Zone -ne 'center' -and $predicted.result.PSObject.Properties['return_rect']) {
        throw 'A split advertised a return frame.'
    }
    if ((Invoke-PublicRequest $request).ok) { throw 'A drop using the stale revision was accepted twice.' }
    $null = Invoke-Moon undo
    Wait-WorkspaceLayout
    if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
        throw "Undo did not restore all four slots after the $Zone drop."
    }
}

function Test-WorkspaceTabs([long]$Editor,[long]$Browser,[long]$Terminal) {
    $hosted = $WorkspaceToolsOnly -and $env:GITHUB_ACTIONS -eq 'true' -and
        $env:MOON_TEST_RUNNER_ENVIRONMENT -eq 'github-hosted' -and $env:RUNNER_OS -eq 'Windows'
    if ($hosted) {
        Initialize-WorkspaceDrag
        Focus-EffectWindow $Browser
        Focus-EffectWindow $Terminal
    }
    $before = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $null = Invoke-Moon window $Terminal group-with $Browser
    Wait-WorkspaceLayout
    $editorFrame = [MoonIntegrationNative]::Frame($Editor)
    $slot = [MoonIntegrationNative]::Frame($Terminal)
    if ([MoonIntegrationNative]::Cloaked($Browser) -ne 0 -or
        ([MoonIntegrationNative]::Frame($Browser)).Left -gt -30000) {
        throw 'The inactive tab must stay selectable in Windows and outside the visible desktop.'
    }
    if ($hosted) {
        Assert-HelperIdentity $Browser
        Assert-HelperIdentity $Terminal
        [MoonWorkspaceDrag]::SwitchTab($Terminal,$helper.Id)
        Wait-Until -Description 'native Alt+Tab selects the other member of the group' -Condition {
            [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -eq $Browser -and
                [long](Invoke-Moon query world).focused -eq $Browser
        }
        Record-Pass 'native Alt+Tab selects the parked group member'
    } else {
        $null = Invoke-Moon tab previous
    }
    Wait-WorkspaceLayout
    if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($Browser)) $slot) -or
        !(Test-EffectFrame ([MoonIntegrationNative]::Frame($Editor)) $editorFrame)) {
        throw 'Switching tabs moved a neighboring window or failed to replace the selected member.'
    }
    $null = Invoke-Moon tab next
    Wait-WorkspaceLayout
    if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($Terminal)) $slot)) { throw 'Cycling did not preserve the slot.' }
    $null = Invoke-Moon undo
    Wait-WorkspaceLayout
    if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
        throw 'Undo did not restore the four separate native tiles.'
    }
    Record-Pass 'one grouped tile cycles in place and Undo restores the neighboring windows'
}

function Test-TileShare([long]$Source, [long]$Neighbor) {
    foreach ($axis in @('width','height')) {
        if ($axis -eq 'height') {
            $catalog = Invoke-Moon query desktop
            $result = Invoke-PublicRequest @{
                version=1; id='share'; method='tile-drop'; generation=$catalog.generation; revision=$catalog.revision
                source=(Get-WorkspaceTarget $catalog $Source)
                target=(Get-WorkspaceTarget $catalog $Neighbor)
                zone='top'; preview=$false
            }
            if (!$result.ok) { throw "Could not create a vertical split. $($result.error)" }
            Wait-WorkspaceLayout
        }
        $null = Invoke-Moon window $Source focus
        Wait-Until -Description 'focus on tile for resizing' -Condition { (Invoke-Moon query world).focused -eq $Source }
        $null = Invoke-Moon balance
        Wait-WorkspaceLayout
        foreach ($expected in @((2/3), (1/3), 0.5)) {
            $before = @(Invoke-Moon query windows | Where-Object visible | Sort-Object id)
            $null = Invoke-Moon cycle-share $axis
            Wait-WorkspaceLayout
            $tiles = @(Invoke-Moon query windows | Where-Object visible)
            $first = ($tiles | Where-Object id -eq $Source).rect.$axis
            $second = ($tiles | Where-Object id -eq $Neighbor).rect.$axis
            if ($tiles.Count -ne 2 -or $first -le 0 -or $second -le 0 -or
                [Math]::Abs($first - $expected * ($first + $second)) -gt 1) {
                throw "Unexpected $axis after cycling the focused tile."
            }
        }
        $other = if ($axis -eq 'width') { 'height' } else { 'width' }
        $null = Invoke-Moon cycle-share $other
        $null = Invoke-Moon undo
        Wait-WorkspaceLayout
        $after = @(Invoke-Moon query windows | Where-Object visible | Sort-Object id)
        if (($before | ConvertTo-Json -Depth 8 -Compress) -ne ($after | ConvertTo-Json -Depth 8 -Compress)) {
            throw "Undo lost the previous $axis after a no-op on the other axis."
        }
    }
    Record-Pass 'tile width and height cycle through thirds and half with one-step Undo'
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
    $original = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $null = Invoke-Moon resize width '+5%'
    Wait-WorkspaceLayout
    $unequal = Invoke-Moon query windows | ForEach-Object { $_.rect.width } | Measure-Object -Maximum -Minimum
    if ($unequal.Maximum - $unequal.Minimum -le 2) { throw 'Fixture resize did not change the split.' }
    $resized = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $null = Invoke-Moon balance
    Wait-WorkspaceLayout
    $sizes = Invoke-Moon query windows | ForEach-Object { $_.rect.width } | Measure-Object -Maximum -Minimum
    if ($sizes.Maximum - $sizes.Minimum -gt 2) { throw 'Balance left unequal tiles.' }
    Record-Pass 'workspace-local cycling and balance match the native layout'

    $balanced = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    foreach ($edit in @(
        @{command='undo'; expected=$resized}
        @{command='undo'; expected=$original}
        @{command='redo'; expected=$resized}
        @{command='redo'; expected=$balanced}
    )) {
        $null = Invoke-Moon $edit.command
        Wait-WorkspaceLayout
        $current = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
        if ($current -ne $edit.expected) { throw "Layout history failed to restore all four positions after $($edit.command)." }
    }
    if ((Invoke-Moon query undo).redo_label) { throw 'Redo stayed available past the newest edit.' }
    Record-Pass 'two Undo and two Redo operations restore the four native frames in order'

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
    $beforeLimit = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $baseline = @(Invoke-Moon query windows | Sort-Object { $_.rect.x })
    $minimum = [uint32]($baseline[0].rect.width + 32)
    Assert-HelperIdentity $a
    if (![MoonTestForeground]::Request($a, $helper.Id, 0x8066, $minimum)) { throw 'Could not increase the fixture minimum.' }
    try {
        Wait-Until -Description 'first tile expands for the visible minimum width' -Condition {
            $entry = (Invoke-Moon query desktop).windows | Where-Object { [long]$_.id -eq $a }
            !$entry.state.floating -and $entry.rect.width -eq $minimum -and $entry.state.tile_minimum.width -eq $minimum
        }
        Wait-WorkspaceLayout
        $limited = @(Invoke-Moon query windows | Sort-Object { $_.rect.x })
        if ($limited.Count -ne 4 -or $limited[1].rect.width -ne ($baseline[1].rect.width - 32) -or
            $limited[2].rect.width -ne $baseline[2].rect.width -or $limited[3].rect.width -ne $baseline[3].rect.width) {
            throw 'The minimum width disturbed another split or left a gap.'
        }
    } finally {
        if (![MoonTestForeground]::Request($a,$helper.Id,0x8066,0)) { throw 'Could not remove the fixture minimum.' }
    }
    Wait-Until -Description 'all four original tile sizes after releasing the minimum' -Condition {
        (@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -eq $beforeLimit
    }
    Wait-WorkspaceLayout
    Record-Pass 'a native minimum width borrows 32 pixels and releasing it restores all four frames'

    Test-WorkspaceDrop $b $c 'center'
    Test-WorkspaceDrop $b $c 'bottom'
    Record-Pass 'swap and split previews match frame placement, reject stale edits and support Undo'
    Test-WorkspaceDrag
    Wait-WorkspaceLayout
    Test-WorkspaceTabs $a $c $b

    foreach ($id in @($c,$d)) {
        $null = Invoke-Moon window $id move-to-workspace 2
        Wait-WorkspaceLayout
    }
    Test-TileShare $a $b
    $null = Invoke-Moon window $b move-to-workspace 2
    Wait-WorkspaceLayout
    Test-WorkspaceDrop $a $b 'center'
    Record-Pass 'both swap destinations match unequal cross-workspace frames and Undo restores all four windows'
    $alone = @(Invoke-Moon query windows | Where-Object visible)
    $entry = Invoke-Moon query desktop | Select-Object -ExpandProperty windows | Where-Object { [long]$_.id -eq $a }
    $monitor = Invoke-Moon query monitors | Where-Object { [string]$_.id -eq $entry.monitor_id }
    $area = $monitor.work_area
    if ($alone.Count -ne 1 -or $alone[0].id -ne $a -or $alone[0].rect.width -gt [Math]::Ceiling(400 * $monitor.scale) -or
        [Math]::Abs(2 * ($alone[0].rect.x - $area.x) + $alone[0].rect.width - $area.width) -gt 2) {
        throw 'Single-window width or center did not match its display.'
    }
    Record-Pass 'single-window width cap centers the last tile and hides three siblings'

    $beforeLoan = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    foreach ($return in @('manual','switch')) {
        $null = Invoke-Moon window $b borrow-here
        Wait-WorkspaceLayout
        $null = Invoke-Moon window $b focus
        Wait-WorkspaceLayout
        $catalog = Invoke-Moon query desktop
        $guest = @($catalog.windows | Where-Object { [long]$_.id -eq $b })
        $here = @(Invoke-Moon query windows | Where-Object visible)
        if ($catalog.active_workspace -ne '1' -or $guest.Count -ne 1 -or $guest[0].workspace -ne '2' -or
            $guest[0].state.borrowed_on -ne '1' -or !$guest[0].state.focused -or
            $here.Count -ne 2 -or $here.id -notcontains $a -or $here.id -notcontains $b) {
            throw 'Borrowing a hidden window changed its home or the active workspace.'
        }
        if ($return -eq 'manual') {
            $null = Invoke-Moon window $b return-borrowed
        } else {
            $null = Invoke-Moon workspace 2
            Wait-WorkspaceLayout
            $homeTiles = @(Invoke-Moon query windows | Where-Object visible)
            if ($homeTiles.Count -ne 3 -or $homeTiles.id -contains $a) { throw 'Leaving did not return the borrowed tile.' }
            $null = Invoke-Moon workspace 1
        }
        Wait-WorkspaceLayout
        if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $beforeLoan) {
            throw 'Returning a borrowed tile changed its neighbors or the original workspace.'
        }
    }
    Record-Pass 'borrowing and focusing a hidden tile preserves its home and both return paths restore all four frames'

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
    $null = Invoke-Moon window $b scratchpad-name Browser
    $null = Invoke-Moon window $c scratchpad-stash
    Wait-WorkspaceLayout
    $null = Invoke-Moon window $c scratchpad-name Shell
    $catalog = Invoke-Moon query desktop
    $duplicate = Invoke-PublicRequest @{
        version=1; id='duplicate'; method='window'; generation=$catalog.generation; revision=$catalog.revision
        target=(Get-WorkspaceTarget $catalog $c)
        action=@{type='scratchpad-name'; name='browser'}
    }
    if ($duplicate.ok -or $duplicate.error -notmatch 'already uses') {
        throw 'Duplicate scratchpad name was not rejected.'
    }
    $null = Invoke-Moon workspace 1
    Wait-WorkspaceLayout
    $null = Invoke-Moon window $b scratchpad-show
    Wait-WorkspaceLayout
    $visible = @(Invoke-Moon query windows | Where-Object visible)
    if ($visible.Count -ne 2 -or $visible.id -notcontains $a -or $visible.id -notcontains $b) {
        throw 'Showing a scratchpad changed the visibility of its peers.'
    }
    $null = Invoke-Moon scratchpad toggle Shell
    Wait-WorkspaceLayout
    $shown = @(Invoke-Moon query desktop | Select-Object -ExpandProperty windows | Where-Object { $_.state.scratchpad_shown })
    if ($shown.Count -ne 1 -or [long]$shown[0].id -ne $c -or $shown[0].state.scratchpad_name -ne 'Shell' -or $shown[0].workspace -ne '1') {
        throw 'Named toggle did not replace the visible scratchpad on this workspace.'
    }
    $null = Invoke-Moon scratchpad toggle Shell
    Wait-WorkspaceLayout
    $visible = @(Invoke-Moon query windows | Where-Object visible)
    if ($visible.Count -ne 1 -or $visible.id -notcontains $a) { throw 'Hiding the named scratchpad changed the pinned peer.' }
    $null = Invoke-Moon window $c scratchpad-release
    Wait-WorkspaceLayout
    $expired = Invoke-PublicRequest @{version=1; id='released'; method='command'; commands=@('scratchpad toggle Shell')}
    if ($expired.ok -or $expired.error -notmatch 'unavailable') { throw 'A released scratchpad name was still active.' }
    $null = Invoke-Moon window $c move-to-workspace 2
    Wait-WorkspaceLayout
    $null = Invoke-Moon scratchpad toggle Browser
    Wait-WorkspaceLayout
    Record-Pass 'named scratchpads reject duplicates, exchange visibility, hide and expire on release'
    $null = Invoke-Moon workspace 2
    Wait-WorkspaceLayout
    $catalog = Invoke-Moon query desktop
    if (@($catalog.windows | Where-Object { [long]$_.id -eq $b -and $_.state.scratchpad -and !$_.state.scratchpad_shown -and !$_.state.visible }).Count -ne 1) {
        throw 'The scratchpad window did not return to hidden state.'
    }
    Record-Pass 'pinned and scratchpad windows follow their expected visibility on both pages'
    $null = Invoke-Moon window $d group-with $c
    Wait-WorkspaceLayout
    if (([MoonIntegrationNative]::Frame($c)).Left -gt -30000) { throw 'Expected a parked tab at shutdown.' }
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
