using Microsoft.Win32;
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;

// The installer and the task both hold Global\MoonWM.InstallOrRemove while here.
// Only the installed applications participate in the live transaction. Inno
// owns its uninstaller, both pinned helpers, license files and the shortcut.
internal static class LiveUpgrade
{
    const string Backup = ".moon-previous";
    const string Journal = "LiveUpgrade";
    const string Retired = "RetiredSettings";
    static readonly string[] Applications = { "moon-settings.exe", "moon.exe" };

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool MoveFileEx(string source, string destination, uint flags);

    static void Move(string source, string destination)
    {
        // In-place replacement of a mapped Windows image is denied. Rename it
        // first, keeping the process and its file identity alive for rollback.
        const uint WriteThrough = 8;
        if (!MoveFileEx(source, destination, WriteThrough))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not move " + Path.GetFileName(source));
    }

    static string Required(RegistryKey key, string name)
    {
        var value = key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames) as string;
        if (String.IsNullOrEmpty(value)) throw new InvalidDataException("Missing update value " + name);
        return value;
    }

    static int Number(string value)
    {
        return Int32.Parse(value, NumberStyles.None, CultureInfo.InvariantCulture);
    }

    static void Phase(RegistryKey state, string phase)
    {
        state.SetValue("Phase", phase);
        state.Flush();
    }

    static void Publish(RegistryKey key)
    {
        key.SetValue("UpdateArchitecture", UpdateBuild.Architecture);
        key.SetValue("UpdateVersion", UpdateBuild.Version);
        key.SetValue("UpdateCommit", UpdateBuild.Commit);
        key.SetValue("UpdateSequence", UpdateBuild.Sequence);
        key.SetValue("UpdateFloor", UpdateBuild.Sequence);
        key.Flush();
    }

    static string Hash(string path)
    {
        using (var digest = SHA256.Create())
        using (var file = File.OpenRead(path))
            return Convert.ToBase64String(digest.ComputeHash(file));
    }

    static bool InUse(string path)
    {
        if (!File.Exists(path)) return false;
        try
        {
            using (File.Open(path, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite | FileShare.Delete))
                return false;
        }
        catch (IOException) { return true; }
        catch (UnauthorizedAccessException) { return true; }
    }

    static void CheckUpgrade(RegistryKey key)
    {
        if (key.GetValue("PendingUpdate") != null ||
            Required(key, "UpdateArchitecture") != UpdateBuild.Architecture ||
            Required(key, "UpdateVersion") == UpdateBuild.Version || Required(key, "UpdateCommit") == UpdateBuild.Commit ||
            Number(Required(key, "UpdateSequence")) < 1 ||
            Number(UpdateBuild.Sequence) <= Number(Required(key, "UpdateFloor")) ||
            Number(UpdateBuild.Sequence) <= Number(Required(key, "UpdateSequence")))
            throw new InvalidDataException("This package cannot update the registered Moon release.");
    }

    static void Prepare(RegistryKey key, string dir)
    {
        CheckUpgrade(key);
        string source = AppDomain.CurrentDomain.BaseDirectory;
        if (UpdateBuild.Protected) InstallationSecurity.CheckAccess(new DirectoryInfo(source));
        string backup = Path.Combine(dir, Backup);
        if (Directory.Exists(backup) || File.Exists(backup))
            throw new IOException("The previous Moon installation directory is occupied.");
        using (var state = key.CreateSubKey(Journal))
        {
            foreach (string value in new[] { "UpdateSequence", "UpdateCommit", "UpdateVersion", "UpdateFloor" })
                state.SetValue(value, Required(key, value));
            state.SetValue("Target", UpdateBuild.Commit);
            Phase(state, "staging");
            Directory.CreateDirectory(backup);
            foreach (string name in Applications)
            {
                string installed = Path.Combine(dir, name);
                string bundle = Path.Combine(source, name);
                if (UpdateBuild.Protected) InstallationSecurity.CheckAccess(new FileInfo(bundle));
                if (FileVersionInfo.GetVersionInfo(installed).ProductVersion != Required(state, "UpdateVersion") ||
                    FileVersionInfo.GetVersionInfo(bundle).ProductVersion != UpdateBuild.Version)
                    throw new InvalidDataException("The Moon executable versions do not match the registered release.");
                state.SetValue(name, Hash(installed));
                using (var input = File.OpenRead(bundle))
                using (var output = new FileStream(Path.Combine(backup, name + ".next"), FileMode.CreateNew, FileAccess.Write))
                {
                    input.CopyTo(output);
                    output.Flush(true);
                }
                state.SetValue(name + ".next", Hash(bundle));
            }
            Phase(state, "prepared");
        }
    }

    static void Activate(RegistryKey key, RegistryKey state, string dir)
    {
        if (state == null || Required(state, "Phase") != "prepared" || Required(state, "Target") != UpdateBuild.Commit)
            throw new InvalidDataException("Moon update staging did not complete.");
        CheckUpgrade(key);
        Phase(state, "moving");
        foreach (string name in Applications)
        {
            string current = Path.Combine(dir, name);
            string previous = Path.Combine(dir, Backup, name);
            if (Hash(current) != Required(state, name) || Hash(previous + ".next") != Required(state, name + ".next"))
                throw new InvalidDataException("Moon files changed during staging.");
            Move(current, previous);
            Move(previous + ".next", current);
        }
        Phase(state, "activated");
    }

    static void Commit(RegistryKey key, RegistryKey state)
    {
        if (state == null || Required(state, "Phase") != "activated" || Required(state, "Target") != UpdateBuild.Commit)
            throw new InvalidDataException("Moon update activation did not complete.");
        Publish(key);
        var now = DateTime.UtcNow;
        key.SetValue("UpdateNext", now.AddHours(6).Ticks.ToString(CultureInfo.InvariantCulture));
        key.DeleteValue("UpdateFailures", false);
        key.SetValue("UpdateStatus", "pending");
        key.SetValue("PendingSince", now.Ticks.ToString(CultureInfo.InvariantCulture));
        key.Flush();
        Phase(state, "pending");
        // Last write is the desktop notification. Recovery can repeat it.
        key.SetValue("PendingUpdate", UpdateBuild.Version);
        key.Flush();
    }

    static void Restore(RegistryKey key, RegistryKey state, string dir, bool rejected)
    {
        // If a new application was started just before power loss, leave its
        // image and IPC identity intact until the next safe recovery attempt.
        foreach (string name in Applications)
            if (File.Exists(Path.Combine(dir, Backup, name)) && InUse(Path.Combine(dir, name)))
                throw new IOException("The new Moon release is still running.");
        key.DeleteValue("PendingUpdate", false);
        key.Flush();
        foreach (string name in Applications)
        {
            string current = Path.Combine(dir, name);
            string previous = Path.Combine(dir, Backup, name);
            if (File.Exists(previous))
            {
                if (Hash(previous) != Required(state, name)) throw new InvalidDataException("Moon backup was modified.");
                if (File.Exists(current)) Move(current, previous + ".next");
                Move(previous, current);
            }
            if (Hash(current) != Required(state, name)) throw new InvalidDataException("Moon backup is unavailable.");
        }
        foreach (string value in new[] { "UpdateSequence", "UpdateCommit", "UpdateVersion" })
            key.SetValue(value, Required(state, value));
        if (!rejected) key.SetValue("UpdateFloor", Required(state, "UpdateFloor"));
        key.SetValue("UpdateStatus", rejected ? "rejected" : "interrupted");
        key.Flush();
    }

    static void RestoreDisplayVersion(RegistryKey state)
    {
        using (var uninstall = Root.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\MoonWM." +
            (UpdateBuild.Protected ? "Machine" : "User") + "_is1", true))
            if (uninstall != null) uninstall.SetValue("DisplayVersion", Required(state, "UpdateVersion"));
    }

    // A Settings window may contain unsaved edits and can outlive multiple
    // releases. Keep the mapped file, separately from the next rollback slot.
    static string RetiredPath(string dir, string id)
    {
        return Path.Combine(dir, ".moon-settings-" + Guid.ParseExact(id, "N").ToString("N") + ".previous");
    }

    static void RetireSettings(RegistryKey key, RegistryKey state, string dir)
    {
        string old = Path.Combine(dir, Backup, "moon-settings.exe");
        if (!InUse(old)) return;
        string digest = Required(state, "moon-settings.exe");
        if (Hash(old) != digest) throw new InvalidDataException("Moon Settings backup was modified.");
        string id = Guid.NewGuid().ToString("N");
        using (var records = key.CreateSubKey(Retired))
        {
            records.SetValue(id, digest);
            records.Flush();
            Move(old, RetiredPath(dir, id));
        }
    }

    static void CollectSettings(RegistryKey key, string dir, bool requireClosed)
    {
        using (var records = key.OpenSubKey(Retired, true))
        {
            if (records == null) return;
            foreach (string id in records.GetValueNames())
            {
                string path = RetiredPath(dir, id);
                if (InUse(path))
                {
                    if (requireClosed) throw new IOException("Close Moon Settings, then retry.");
                    continue;
                }
                if (File.Exists(path))
                {
                    if (Hash(path) != Required(records, id)) throw new InvalidDataException("Retired Moon Settings was modified.");
                    File.Delete(path);
                }
                records.DeleteValue(id);
            }
            if (records.ValueCount != 0) return;
        }
        key.DeleteSubKey(Retired);
    }

    static void Cleanup(RegistryKey key, RegistryKey state, string dir)
    {
        Phase(state, "cleaning");
        key.DeleteValue("PendingUpdate", false);
        key.DeleteValue("PendingSince", false);
        key.Flush();
        string backup = Path.Combine(dir, Backup);
        if (Directory.Exists(backup))
        {
            RetireSettings(key, state, dir);
            foreach (string name in Applications)
            {
                File.Delete(Path.Combine(backup, name + ".next"));
                File.Delete(Path.Combine(backup, name));
            }
            Directory.Delete(backup, false);
        }
        if (UpdateBuild.Protected) InstallationSecurity.RetirePreviousSigners();
        key.DeleteSubKey(Journal);
        key.Flush();
    }

    static void Recover(RegistryKey key, RegistryKey state, string dir, string action)
    {
        string phase = state.GetValue("Phase") as string;
        if (phase == null)
        {
            // No staging directory is created until the first phase is durable.
            key.DeleteSubKey(Journal);
            return;
        }
        if (phase == "pending")
        {
            if (action == "live-recover")
            {
                string version = Required(key, "UpdateVersion");
                if (key.GetValue("PendingUpdate") as string != version)
                {
                    key.SetValue("PendingUpdate", version);
                    key.Flush();
                }
                return;
            }
            if (action == "live-reject")
            {
                foreach (string name in Applications)
                    if (InUse(Path.Combine(dir, name)))
                        throw new IOException("The new Moon release is still running.");
                phase = "reverting";
                Phase(state, phase);
            }
            else if (InUse(Path.Combine(dir, Backup, "moon.exe")))
            {
                if (action == "live-finalize") return;
                throw new IOException("The previous Moon process is still running.");
            }
        }
        if (phase == "moving" || phase == "activated" || phase == "reverting")
            Restore(key, state, dir, phase == "reverting");
        else if (phase != "pending" && phase != "cleaning" && phase != "staging" && phase != "prepared")
            throw new InvalidDataException("Unknown Moon live update state.");
        if (phase == "pending") key.SetValue("UpdateStatus", "current");
        else if (phase != "cleaning") RestoreDisplayVersion(state);
        Cleanup(key, state, dir);
    }

    static RegistryKey Root { get { return UpdateBuild.Protected ? Registry.LocalMachine : Registry.CurrentUser; } }

    internal static void Run(string action, string directory)
    {
        if (UpdateBuild.Protected)
        {
            if (!String.Equals(directory, InstallationSecurity.InstallDirectory, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Unexpected protected installation directory.");
            InstallationSecurity.CheckInstallationPath();
        }
        using (var key = Root.OpenSubKey(@"Software\MoonWM\" +
            (UpdateBuild.Protected ? "MachineInstall" : "UserInstall"), true))
        {
            if (key == null || !String.Equals(Required(key, "Directory"), directory, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("This Moon installation is no longer registered.");
            if (action == "live-recover") CollectSettings(key, directory, false);
            if (action == "live-manual" || action == "live-uninstall" || action == "live-remove")
            {
                CollectSettings(key, directory, true);
                if (InUse(Path.Combine(directory, Backup, "moon-settings.exe")))
                    throw new IOException("Close Moon Settings, then retry.");
                if (action == "live-uninstall") return;
            }
            using (var state = key.OpenSubKey(Journal, true))
            {
                switch (action)
                {
                    case "live-manual":
                        // Existing installations predating updates have no floor.
                        if (key.GetValue("UpdateFloor") != null &&
                            Number(UpdateBuild.Sequence) < Number(Required(key, "UpdateFloor")))
                            throw new InvalidDataException("Install the same or a newer Moon release.");
                        if (UpdateBuild.Sequence != "0" && UpdateBuild.Sequence == key.GetValue("UpdateSequence") as string &&
                            (Required(key, "UpdateCommit") != UpdateBuild.Commit || Required(key, "UpdateVersion") != UpdateBuild.Version))
                            throw new InvalidDataException("The registered Moon release identity differs from this package.");
                        return;
                    case "live-check":
                        if (state != null) throw new IOException("A previous Moon update is still pending.");
                        CheckUpgrade(key);
                        return;
                    case "live-prepare":
                        if (state != null) throw new IOException("A previous Moon update is still pending.");
                        Prepare(key, directory);
                        return;
                    case "live-activate":
                        Activate(key, state, directory);
                        return;
                    case "live-commit":
                        Commit(key, state);
                        return;
                    case "live-recover":
                        // Signing precedes file staging. A power loss in that gap
                        // may have left a new local certificate with no journal.
                        if (state == null && UpdateBuild.Protected)
                            InstallationSecurity.RetirePreviousSigners(true);
                        goto case "live-finalize";
                    case "live-finalize":
                    case "live-reject":
                        if (state != null) Recover(key, state, directory, action);
                        return;
                    case "live-reset":
                        // Never restore an interrupted operation over freshly copied files.
                        if (state != null && Required(state, "Phase") != "pending")
                            throw new IOException("The previous Moon upgrade has not completed recovery.");
                        goto case "live-remove";
                    case "live-remove":
                        if (state != null) Recover(key, state, directory, action);
                        foreach (string value in new[] { "PendingUpdate", "PendingSince", "UpdateNext", "UpdateFailures", "UpdateStatus",
                            "UpdateVersion", "UpdateCommit", "UpdateSequence", "UpdateFloor", "UpdateArchitecture" })
                            key.DeleteValue(value, false);
                        if (action == "live-reset") Publish(key);
                        key.Flush();
                        return;
                    default: throw new ArgumentException("Unknown Moon update operation.");
                }
            }
        }
    }
}
