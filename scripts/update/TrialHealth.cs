using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;

[assembly: DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
internal static class TrialHealth
{
    const string Health = @"Software\MoonWM\UpdateHealth";

    [DllImport("kernel32.dll")]
    static extern SafeProcessHandle OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    static extern bool QueryFullProcessImageName(SafeProcessHandle process, uint flags, StringBuilder name, ref int size);
    [DllImport("kernel32.dll")]
    static extern bool GetProcessTimes(SafeProcessHandle process, out long created, out long exit, out long kernel, out long user);
    [DllImport("advapi32.dll")]
    static extern bool OpenProcessToken(SafeProcessHandle process, uint access, out SafeAccessTokenHandle token);
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern int RegGetValue(SafeRegistryHandle root, string path, string value, uint flags,
                                  IntPtr kind, StringBuilder data, ref int bytes);

    // A Windows user can write its own HKCU values. A rejection by an
    // unrelated account must never roll back a machine installation. Match
    // the owner of an actual pre-update process, including its creation time.
    static HashSet<string> PreviousOwners(string directory, long since)
    {
        string previous = Path.Combine(directory, ".moon-previous", "moon.exe");
        var owners = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (Process item in Process.GetProcessesByName("moon"))
        using (item)
        using (var process = OpenProcess(0x1000, false, item.Id)) // QUERY_LIMITED_INFORMATION
        {
            if (process.IsInvalid) continue;
            int size = 32768;
            var name = new StringBuilder(size);
            if (!QueryFullProcessImageName(process, 0, name, ref size) ||
                !String.Equals(name.ToString(), previous, StringComparison.OrdinalIgnoreCase)) continue;
            long created, exit, kernel, user;
            if (!GetProcessTimes(process, out created, out exit, out kernel, out user) ||
                DateTime.FromFileTimeUtc(created).Ticks > since) continue;
            SafeAccessTokenHandle token;
            if (!OpenProcessToken(process, 8, out token)) continue; // TOKEN_QUERY
            using (token)
            using (var identity = new WindowsIdentity(token.DangerousGetHandle()))
                owners.Add(identity.User.Value);
        }
        return owners;
    }

    // Bound even malformed account data. There is no path, command or release
    // selection in this channel. The machine's local transaction owns those.
    static string Read(RegistryKey hive, string path, string field)
    {
        var value = new StringBuilder(64);
        int bytes = value.Capacity * 2;
        const uint StringOnly = 2; // RRF_RT_REG_SZ
        try
        {
            using (var key = hive.OpenSubKey(path))
            {
                if (key == null) return null;
                return RegGetValue(key.Handle, null, field, StringOnly, IntPtr.Zero, value, ref bytes) == 0
                    ? value.ToString() : null;
            }
        }
        catch (UnauthorizedAccessException) { return null; }
        catch (System.Security.SecurityException) { return null; }
        catch (IOException) { return null; }
    }

    internal static bool Rejected(string path, string version, long since, out bool confirmed)
    {
        if (!UpdateBuild.Protected)
        {
            string result = Read(Registry.CurrentUser, Health, "User");
            confirmed = result == version + ":confirmed";
            return result == version + ":rejected";
        }
        confirmed = false;
        var rejected = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (string account in Registry.Users.GetSubKeyNames())
        {
            if (!account.StartsWith("S-1-", StringComparison.Ordinal) ||
                account.EndsWith("_Classes", StringComparison.OrdinalIgnoreCase)) continue;
            string result = Read(Registry.Users, account + "\\" + Health, "Machine");
            if (result == version + ":rejected") rejected.Add(account);
            if (result == version + ":confirmed") confirmed = true;
        }
        if (confirmed || rejected.Count == 0) return false;
        var owners = PreviousOwners(path, since);
        return owners.Count != 0 && owners.IsSubsetOf(rejected);
    }
}
