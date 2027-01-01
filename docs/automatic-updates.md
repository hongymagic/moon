# Automatic updates

[Setup and upgrades](installation.md#automatic-updates) covers the first install.
This page describes what an installed client trusts, how a live session changes
hands, and how to publish and verify a release.

## What runs on the PC

Setup registers a recurring [Windows scheduled task](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskfolder-registertaskdefinition).
It runs the installed `MoonUpdate.exe check` every 15
minutes, including on battery. The first network check runs about 15 minutes
after setup. Moon then checks GitHub every 30 minutes. Between checks, the
task handles local recovery and cleanup. Failures back off from 15 minutes
to four hours, plus jitter. Windows can catch up after sleep. An offline PC
keeps working.

| Edition | Recurring task | Security context | Registration |
| --- | --- | --- | --- |
| Per user | `MoonWM.Update.<SID>` | Signed-in account, limited privileges | `HKCU\Software\MoonWM\UserInstall` |
| Program Files | `MoonWM.Update.Machine` | Local System, outside the desktop session | `HKLM\Software\MoonWM\MachineInstall` |

Program Files installations also register `MoonWM.UpdateNow.Machine`. This
task has no triggers. Its only action is `MoonUpdate.exe install`. Interactive
users can read and run it. Only administrators and Local System can modify
it. A live upgrade from a version with only the recurring task adds the new
action without changing the recurring task or its permissions.

Neither machine task accepts an installation path, URL or command from a user
session. The helper requires the protected Program Files directory, checks ownership
and write permissions, and rejects reparse points. Only the desktop daemon
starts its successor. The task never asks the user to approve elevation or
launches a window manager as Local System.

The helper uses the inbox .NET Framework 4.8 baseline for the earliest
supported Windows 11 version. Newer Windows versions include 4.8.1.
The target framework attribute enables the OS TLS policy even when using
Windows' inbox C# compiler. [Windows compatibility](https://learn.microsoft.com/en-us/dotnet/framework/install/on-windows-and-server)
and [TLS defaults](https://learn.microsoft.com/en-us/dotnet/framework/network-programming/tls)

## Release verification

1. The updater requests `moon-update-v1.json` from the public GitHub **Latest**
   release. It limits redirects to approved HTTPS hosts, bounds reads and
   rejects metadata over 32 KiB. No personal configuration, window data or
   health report goes to the release server.
2. The envelope carries a base64 payload and signature. The client checks an
   RSA-3072 PKCS#1 v1.5 signature with SHA-256 over the original UTF-8 bytes
   against [the embedded public key](../scripts/update-public.pem). It checks
   the schema, product, stable channel, commit, release date and all four
   installer identities. The maximum validity period is 90 days with five
   minutes of clock skew allowed at issuance. If the feed expires, clients
   wait for fresh signed metadata.
3. The release sequence is the commit count on the first-parent history of
   `main`. It must exceed both the installed sequence and the highest accepted
   sequence. Date-based tags can arrive out of order when CI jobs overlap.
   The publisher signs only the release advancing **Latest** and rejects a
   divergent history.
4. The updater constructs the GitHub asset URL for the installed architecture
   and edition, limits downloads to 128 MiB, and rechecks **Latest** before
   installation. It verifies length, SHA-256 and installer product version
   while denying writes and deletion through process creation. The installer
   rechecks registration, release identity and the installation lock before
   changing any application files.

Windows publisher signing and feed signing have separate purposes. The feed
signature is required for every unattended update. UIAccess additionally
requires a Windows-trusted executable. See [Windows signing](installation.md#signing)
for the publisher and local certificate options.

## Handoff and recovery

Setup stages the new pair beside the installed applications. Its durable
`LiveUpgrade` record tracks file hashes and progress. The old files move to
`.moon-previous` before the new files take their usual paths. A mapped image
can keep running through the rename. Only a complete pair with the required
trust gets a `PendingUpdate` marker. The next task run recovers interrupted
file moves before considering another release.

Each active session checks the marker independently. On an idle desktop
the replacement verifies the previous owner, configuration, restart journal,
monitors, live windows and token capabilities. The manager keeps processing
events until the replacement signals readiness. A final durable checkpoint
names the successor and records its process creation time. The previous
manager releases its desktop resources and session lock before the new one
claims them. The new owner restores the same workspace trees, focus and
original restoration records. A later **Exit** can therefore restore the
positions from before Moon first managed those windows.

A preflight failure leaves the original manager in charge. During adoption
the old manager and its watchdog stay available to resume the session if
startup fails. A failed trial leaves the update sequence floor in place.
Subsequent checks can install a newer fix without repeatedly installing the
same failed release. The installer and recovery helpers stay together at the
newer version because the uninstaller pins their hashes.

A version-specific result is recorded under
`HKCU\Software\MoonWM\UpdateHealth`. For a machine rollback, the helper
requires rejection from the accounts running the previous image before
the trial and checks for conflicting confirmations. It waits while a new
application is still mapped. A healthy launch allows cleanup once the
old manager has exited. After 24 hours the same cleanup can proceed for
an installation with no running manager. Old Settings windows may keep
their drafts open through later upgrades. The helper tracks their retired
images separately and collects them after the windows close.

## Inspect a client

**Settings → Update** reads the registration for the running copy of Settings.
The time under **Next check** comes from `UpdateNext`. Moon counts 30 minutes
from the start of a successful check or the installation of a new release.
It allows up to a minute of variation in the task start time so a slightly
early wake can still check GitHub. Retries wait for the full backoff.
Windows may run the task later.

**Check for updates** runs the installed `MoonUpdate.exe query` as the signed-in
user. It verifies the same signed feed and checks the installed sequence and
release floor. It never stages an installer or writes to the registration.
The query shares the task and installation locks so that Setup can replace
the helper safely. If another operation holds a lock, try again after it finishes.

**Update now** appears after a check finds a newer eligible release. For a
per-user installation, Settings starts `MoonUpdate.exe install` directly.
For Program Files, Settings checks the [registered action](https://learn.microsoft.com/en-us/windows/win32/api/taskschd/nf-taskschd-iregisteredtask-run)
and asks Task Scheduler to run it without parameters. Both paths verify
the latest release again. They can run before the next automatic check.
They share the automatic updater's locks, release floor and recovery checks.
The helper limits manual download attempts to one per minute per installation.
Settings reports success after Setup commits the new version. The desktop
handoff may still be in progress.

`moon query stats` reports the live process and version. These read-only
PowerShell commands show the installed version and last check result.

```powershell
Get-ScheduledTask -TaskName 'MoonWM.Update.*','MoonWM.UpdateNow.Machine' -ErrorAction SilentlyContinue | Get-ScheduledTaskInfo
Get-ItemProperty 'HKCU:\Software\MoonWM\UserInstall','HKLM:\Software\MoonWM\MachineInstall' -ErrorAction SilentlyContinue |
    Select-Object UpdateVersion,UpdateSequence,UpdateFloor,UpdateStatus,PendingUpdate
```

`installing` means the verified installer was launched. `pending` means
Setup activated the files. Moon must finish switching versions before it
can install another release. Settings distinguishes a pending launch from
cleanup after this account confirms the new version. An immediate request
can finish cleanup if the previous manager has exited. `retry-*` records the error
class without a network URL or credentials. `interrupted` and `rejected`
indicate recovery. `current` indicates no further installation is due.
If a task was removed or disabled by policy, resolve the policy and run
a same-edition signed release installer to repair the registration.

## Release operator setup

The Windows build job sets `MOON_RELEASE_VERSION`, `MOON_UPDATE_SEQUENCE`
and `MOON_UPDATE_COMMIT`. Without a release identity, local builds omit the
task. An isolated publish job validates transferred packages before signing
the feed. It requires a PKCS#8 PEM environment secret named
`MOON_UPDATE_SIGNING_KEY` in the `moon-updates` GitHub environment, restricted
to the `main` branch. Missing or mismatched keys stop publication.

Before the first enabled release, run the following from the repository root
on the signing workstation using PowerShell 7.5 or later, authenticated to
GitHub CLI as a repository administrator. Run one writer at a time.

```powershell
pwsh -NoProfile -File .\scripts\provision-update-signing.ps1
```

The script expects the matching RSA private key as binary PKCS#8 protected
with [Windows DPAPI](https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.protecteddata)
in CurrentUser scope, without extra entropy, at
`%LOCALAPPDATA%\MoonRelease\update-v1.pkcs8.dpapi`. It checks the public key
before contacting GitHub, verifies the deployment policy, and passes the
private key over an anonymous pipe to [GitHub CLI](https://cli.github.com/manual/gh_secret_set).
An existing secret is left untouched. Retain an independently protected
recovery copy of the signing key. A replacement public key requires a client
transition signed by the currently trusted key. Loss of the only private key
requires manual installation of a new trusted build.

Protect changes to the release workflow, signing scripts and `main`. A
compromised signing job can publish code that runs with machine privileges.
Keep release history intact. To withdraw a bad release, publish a corrected
commit with a higher sequence, even when that commit reverts an earlier
change. [GitHub environment secrets](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows)

## Validation

- `bun test ./scripts/release-version.test.ts ./scripts/update-feed.test.ts`
  checks release ordering, key matching and complete signed package sets.
- On Windows, `scripts/validate-update-feed.ps1` verifies the Bun publisher
  against the native verifier and exercises provisioning with a fake GitHub
  CLI. `scripts/validate-live-upgrade.ps1` tests mapped executables, recovery,
  account ownership, replay rejection and multiple open Settings generations.
- On disposable GitHub-hosted Windows desktops, `scripts/validate-live-update.ps1`
  builds two versions using an ephemeral key and a file transport in a private
  source copy. It exercises the recurring task and the Settings worker
  separately, with administrator rights removed from the requesting process.
  It also verifies task permissions and migration. Both runs check the
  replacement process, compare the two-workspace layout and native window
  frames, verify exit restoration, then check finalization and removal.
  CI runs each edition on x64 and Arm64. Production builds have no alternate
  feed or key switch.
  `-PackageOnly -FixtureBuildRoot` accepts prebuilt version directories for an
  offline package check that never installs or launches Moon.
