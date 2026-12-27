using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;
using System.Text;
using System.Text.RegularExpressions;

// Migrate the v1 protected install owned by the approving account. The
// installer holds both generations' machine locks throughout these calls.
internal static class LegacyMigration
{
    const string Transaction = @"Software\MoonWM\LegacyMigration";
    const string Machine = @"Software\MoonWM\MachineInstall";
    const string Preferences = @"Software\MoonWM\Preferences";
    const string Uninstall = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\";
    const string TaskPrefix = "-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand ";
    // SHA-256 of the fixed body of v1 Get-MoonTaskLaunchScript, LF-normalized.
    const string TaskBodyHash = "C9FE216A2F635616FA1A604383C80C080277FFC276A7DE2E34C82476E53091F1";
    static readonly string DirectoryPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "moon");
    static readonly string ReceiptPath = Path.Combine(DirectoryPath, "installation.json");
    static readonly string Backup = Path.Combine(DirectoryPath, ".migration-v1");
    static readonly string[] Images = { "moon.exe", "moon-settings.exe" };
    static readonly string[] Scripts = { "install-common.ps1", "setup.ps1", "uninstall.ps1" };
    static readonly string Shortcut = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "Moon.lnk");
    const RegistryValueOptions Raw = RegistryValueOptions.DoNotExpandEnvironmentNames;

    [DataContract] sealed class Receipt
    {
        [DataMember(IsRequired = true)] public int version { get; set; }
        [DataMember(IsRequired = true)] public string owner_sid { get; set; }
        [DataMember(IsRequired = true)] public string install_id { get; set; }
        [DataMember(IsRequired = true)] public string task_name { get; set; }
        [DataMember(IsRequired = true)] public string[] files { get; set; }
        [DataMember(IsRequired = true)] public string[] certificate_thumbprints { get; set; }
        [DataMember(IsRequired = true)] public string active_certificate { get; set; }
        [DataMember(IsRequired = true)] public Shell shell { get; set; }
        [DataMember(IsRequired = true)] public UserPath user_path { get; set; }
        [DataMember] public string config_path { get; set; }
    }
    [DataContract] sealed class Shell
    {
        [DataMember(IsRequired = true)] public string uninstall_key { get; set; }
        [DataMember(IsRequired = true)] public string shortcut_path { get; set; }
        [DataMember(IsRequired = true)] public string shortcut_sha256 { get; set; }
    }
    [DataContract] sealed class UserPath
    {
        [DataMember(IsRequired = true)] public bool owned { get; set; }
        [DataMember(IsRequired = true)] public string entry { get; set; }
        [DataMember] public bool separator_added { get; set; }
        [DataMember] public bool value_existed { get; set; }
        [DataMember] public string kind { get; set; }
    }

    static bool Same(string left, string right) { return String.Equals(left, right, StringComparison.OrdinalIgnoreCase); }
    static void Require(bool ok, string reason) { if (!ok) throw new InvalidDataException(reason); }
    static bool Matches(string value, string pattern) { return value != null && Regex.IsMatch(value, @"\A(?:" + pattern + @")\z", RegexOptions.CultureInvariant); }
    static string Digest(Stream stream)
    {
        using (var hash = SHA256.Create()) return BitConverter.ToString(hash.ComputeHash(stream)).Replace("-", "");
    }
    static string FileHash(string file) { using (var input = File.OpenRead(file)) return Digest(input); }
    static byte[] ReadReceipt()
    {
        using (var stream = File.OpenRead(ReceiptPath))
        {
            Require(stream.Length > 0 && stream.Length <= 65536, "The legacy installation receipt has an unexpected length.");
            using (var bytes = new MemoryStream()) { stream.CopyTo(bytes); return bytes.ToArray(); }
        }
    }
    static Receipt Parse(byte[] bytes)
    {
        Receipt r;
        using (var stream = new MemoryStream(bytes, false))
            r = (Receipt)new DataContractJsonSerializer(typeof(Receipt)).ReadObject(stream);
        using (var owner = WindowsIdentity.GetCurrent())
            Require(r != null && r.version == 1 && owner.User.Value == r.owner_sid, "Run Setup from the Windows account that owns this Moon installation.");
        Require(Matches(r.install_id, "[0-9a-f]{32}") && r.task_name == "moon-" + r.owner_sid &&
            r.shell != null && Same(r.shell.uninstall_key, Uninstall + "moon-" + r.install_id) &&
            Same(r.shell.shortcut_path, Shortcut) && Matches(r.shell.shortcut_sha256, "[a-fA-F0-9]{64}"),
            "The legacy Moon registration does not match this account.");
        Require(r.files != null && Images.Concat(Scripts).All(r.files.Contains) && r.files.All(f =>
            Images.Contains(f) || Scripts.Contains(f) || Matches(f, @"moon\.previous\.[0-9a-f]{32}\.exe")),
            "Finish or repair the earlier Moon installation before migrating it.");
        Require(r.certificate_thumbprints != null && r.certificate_thumbprints.Length > 0 &&
            r.certificate_thumbprints.All(t => Matches(t, "[A-Fa-f0-9]{40}")) &&
            r.certificate_thumbprints.Contains(r.active_certificate, StringComparer.OrdinalIgnoreCase),
            "The legacy Moon certificate receipt is invalid.");
        Require(r.user_path != null && Same(r.user_path.entry, DirectoryPath) &&
            (!r.user_path.owned || r.user_path.kind == "String" || r.user_path.kind == "ExpandString"), "The legacy PATH ownership record is invalid.");
        if (r.config_path != null)
        {
            Require(Regex.IsMatch(r.config_path, @"^(?:[a-zA-Z]:[\\/]|\\\\(?![?.]\\)[^\\]+\\[^\\]+\\)") &&
                r.config_path.IndexOfAny(Path.GetInvalidPathChars()) < 0, "The legacy custom configuration path is invalid.");
            r.config_path = Path.GetFullPath(r.config_path);
        }
        return r;
    }
    static void CheckRegistration(Receipt r, bool required)
    {
        using (var reg = Registry.CurrentUser.OpenSubKey(r.shell.uninstall_key))
        {
            Require(!required || reg != null, "Moon's legacy Installed apps registration is missing.");
            if (reg != null) Require(reg.SubKeyCount == 0 && (string)reg.GetValue("MoonInstallId") == r.install_id &&
                (string)reg.GetValue("MoonOwnerSid") == r.owner_sid && Same((string)reg.GetValue("InstallLocation"), DirectoryPath),
                "Another installation owns the legacy Installed apps registration.");
        }
        if (File.Exists(Shortcut))
        {
            Require((File.GetAttributes(Shortcut) & FileAttributes.ReparsePoint) == 0 &&
                Same(FileHash(Shortcut), r.shell.shortcut_sha256), "The legacy Moon Start shortcut has changed. Move it aside, then retry.");
        }
    }

    static string PrincipalSid(string user)
    {
        return user.StartsWith("S-1-", StringComparison.OrdinalIgnoreCase) ? new SecurityIdentifier(user).Value :
            ((SecurityIdentifier)new NTAccount(user).Translate(typeof(SecurityIdentifier))).Value;
    }
    static void CheckAction(string arguments, Receipt r)
    {
        Require(arguments != null && arguments.StartsWith(TaskPrefix, StringComparison.Ordinal) && arguments.Length < 32768,
            "The legacy sign-in task has an unexpected command.");
        var decoded = Encoding.Unicode.GetString(Convert.FromBase64String(arguments.Substring(TaskPrefix.Length))).Replace("\r\n", "\n");
        string target = Path.Combine(DirectoryPath, "moon.exe").Replace("'", "''");
        if (r.config_path == null && Same(decoded, "Start-Process -FilePath '" + target + "' -ArgumentList 'start --background' -WindowStyle Hidden")) return;
        string launch = "start --background";
        if (r.config_path != null)
        {
            string path = r.config_path;
            if (path.Any(Char.IsWhiteSpace)) path = "\"" + path + new string('\\', path.Length - path.TrimEnd('\\').Length) + "\"";
            launch += " --config " + path.Replace("'", "''");
        }
        string[] lines = decoded.Split(new[] {'\n'}, 3);
        Require(lines.Length == 3 && Same(lines[0], "$target='" + target + "'") && Same(lines[1], "$arguments='" + launch + "'"),
            "The legacy sign-in task selects a different Moon application or configuration.");
        using (var body = new MemoryStream(Encoding.UTF8.GetBytes(lines[2])))
            Require(Digest(body) == TaskBodyHash, "The legacy sign-in task script has changed.");
    }
    // The helper only inspects, disables, restores or removes the known task.
    // A task action is never executed by the migration.
    static bool Task(Receipt r, string operation, bool enabled = false)
    {
        dynamic scheduler = Activator.CreateInstance(Type.GetTypeFromProgID("Schedule.Service", true));
        scheduler.Connect();
        dynamic folder = scheduler.GetFolder(@"\");
        dynamic task;
        try { task = folder.GetTask(r.task_name); }
        catch (Exception ex) {
            // IDispatch can project HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND) as
            // FileNotFoundException rather than COMException on .NET Framework.
            if (ex.HResult == unchecked((int)0x80070002))
            {
                if (operation == "set" && enabled)
                    throw new IOException("The previously enabled Moon sign-in task disappeared. Repair the legacy installation to restore it.", ex);
                return false;
            }
            throw;
        }
        dynamic definition = task.Definition;
        dynamic principal = definition.Principal;
        Require((string)definition.RegistrationInfo.Description == "moon installation " + r.install_id + "; owner " + r.owner_sid &&
            (int)principal.RunLevel == 0 && PrincipalSid((string)principal.UserId) == r.owner_sid &&
            (int)definition.Actions.Count == 1, "The legacy sign-in task belongs to a different installation.");
        dynamic action = definition.Actions.Item(1);
        Require((int)action.Type == 0 && Same((string)action.Path,
            Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe")), "Unexpected legacy task executable.");
        CheckAction((string)action.Arguments, r);
        bool previous = task.Enabled;
        if (operation == "remove") folder.DeleteTask(r.task_name, 0);
        if (operation == "set" && previous != enabled) task.Enabled = enabled;
        return previous;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct ProviderInfo
    {
        public string Container, Provider;
        public uint ProviderType, Flags, ParameterCount;
        public IntPtr Parameters;
        public uint KeySpec;
    }
    [DllImport("crypt32.dll", ExactSpelling = true, SetLastError = true)]
    static extern bool CertGetCertificateContextProperty(IntPtr cert, uint id, IntPtr data, ref uint size);

    static void LegacyKey(X509Certificate2 cert, bool remove)
    {
        // Read the Windows binding directly. Framework GetRSAPrivateKey can
        // fall back to a legacy CSP, which cannot open a CNG machine container.
        uint size = 0;
        if (!CertGetCertificateContextProperty(cert.Handle, 2, IntPtr.Zero, ref size))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        Require(size >= Marshal.SizeOf(typeof(ProviderInfo)) && size <= 65536, "Invalid legacy key provider information.");
        IntPtr memory = Marshal.AllocHGlobal((int)size);
        ProviderInfo info;
        try
        {
            if (!CertGetCertificateContextProperty(cert.Handle, 2, memory, ref size)) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            info = (ProviderInfo)Marshal.PtrToStructure(memory, typeof(ProviderInfo));
        }
        finally { Marshal.FreeHGlobal(memory); }
        Require(info.ProviderType == 0 && (info.Flags & 0x20) != 0 &&
            info.Provider == CngProvider.MicrosoftSoftwareKeyStorageProvider.Provider && !String.IsNullOrEmpty(info.Container),
            "The legacy certificate is not bound to the expected machine key provider.");
        if (!remove) return;
        CngKey key;
        try { key = CngKey.Open(info.Container, CngProvider.MicrosoftSoftwareKeyStorageProvider, CngKeyOpenOptions.MachineKey | CngKeyOpenOptions.Silent); }
        catch (CryptographicException error)
        {
            // Interrupted after deleting the key but before deleting its certificate.
            if (error.HResult == unchecked((int)0x80090016) || error.HResult == unchecked((int)0x80090011)) return;
            throw;
        }
        using (key)
        using (var stored = new RSACng(key))
        using (var expected = cert.GetRSAPublicKey())
        {
            var a = stored.ExportParameters(false);
            var b = expected.ExportParameters(false);
            Require(key.IsMachineKey && key.ExportPolicy == CngExportPolicies.None && a.Modulus.SequenceEqual(b.Modulus) &&
                a.Exponent.SequenceEqual(b.Exponent), "The stored machine key does not match Moon's legacy signing certificate.");
            key.Delete();
        }
    }

    static void Certificates(Receipt r, bool remove)
    {
        foreach (var name in new[] { StoreName.TrustedPublisher, StoreName.Root, StoreName.My })
        using (var store = new X509Store(name, StoreLocation.LocalMachine))
        {
            store.Open((remove ? OpenFlags.ReadWrite : OpenFlags.ReadOnly) | OpenFlags.OpenExistingOnly);
            foreach (var print in r.certificate_thumbprints)
            foreach (var certificate in store.Certificates.Find(X509FindType.FindByThumbprint, print, false))
            using (certificate)
            {
                Require(Same(certificate.Thumbprint, print) && certificate.Subject == "CN=moon code signing " + r.install_id,
                    "A recorded legacy signing certificate belongs to another installation.");
                var usage = certificate.Extensions.OfType<X509EnhancedKeyUsageExtension>().SelectMany(e => e.EnhancedKeyUsages.Cast<Oid>());
                Require(usage.Select(o => o.Value).SequenceEqual(new[] {"1.3.6.1.5.5.7.3.3"}), "Unexpected purpose for the legacy signing certificate.");
                if (name == StoreName.My && certificate.HasPrivateKey)
                    LegacyKey(certificate, remove);
                if (remove) store.Remove(certificate);
            }
        }
    }

    static void RemovePath(UserPath old)
    {
        if (!old.owned) return;
        using (var key = Registry.CurrentUser.OpenSubKey("Environment", true))
        {
            if (key == null) return;
            string value = key.GetValue("Path", null, Raw) as string;
            if (value == null) return;
            var kind = key.GetValueKind("Path");
            Require(kind == RegistryValueKind.String || kind == RegistryValueKind.ExpandString, "Unexpected user PATH registry type.");
            string[] parts = value.Split(';');
            // Identical duplicates are indistinguishable from a subsequent user edit.
            if (parts.Count(p => p == old.entry) != 1) return;
            int i = Array.IndexOf(parts, old.entry);
            string updated = String.Join(";", parts.Where((p, index) => index != i));
            if (i == parts.Length - 1 && i > 0 && !old.separator_added) updated += ";";
            Require((string)key.GetValue("Path", null, Raw) == value && key.GetValueKind("Path") == kind,
                "Your PATH changed during migration. Retry to preserve the newer value.");
            if (updated.Length == 0 && !old.value_existed && kind.ToString() == old.kind) key.DeleteValue("Path");
            else key.SetValue("Path", updated, kind);
        }
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFile(string path, uint access, uint sharing, IntPtr security, uint mode, uint flags, IntPtr template);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern uint GetFinalPathNameByHandle(SafeFileHandle file, StringBuilder path, uint size, uint flags);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle file, int infoClass, ref byte value, uint size);

    static void RemoveShortcut(Receipt r)
    {
        // Bind both validation and removal to one non-reparse file handle.
        using (var file = CreateFile(Shortcut, 0x80010000, 1, IntPtr.Zero, 3, 0x00200000, IntPtr.Zero))
        {
            if (file.IsInvalid)
            {
                int code = Marshal.GetLastWin32Error();
                if (code == 2 || code == 3) return;
                throw new System.ComponentModel.Win32Exception(code);
            }
            var resolved = new StringBuilder(32768);
            uint length = GetFinalPathNameByHandle(file, resolved, (uint)resolved.Capacity, 0);
            string expected = Shortcut.StartsWith(@"\\", StringComparison.Ordinal) ? @"\\?\UNC\" + Shortcut.Substring(2) : @"\\?\" + Shortcut;
            Require(length > 0 && length < resolved.Capacity && Same(resolved.ToString(), expected), "The legacy Start shortcut path was redirected.");
            using (var input = new FileStream(file, FileAccess.Read))
            {
                Require(input.Length <= 1024 * 1024 && Same(Digest(input), r.shell.shortcut_sha256), "Your Moon Start shortcut changed during migration.");
                byte delete = 1;
                if (!SetFileInformationByHandle(file, 4, ref delete, 1)) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            }
        }
    }

    static void Save(RegistryKey tx, string name, object value)
    {
        tx.SetValue(name, value);
        tx.Flush();
    }
    static void CopyDurable(string source, string dest)
    {
        using (var input = File.OpenRead(source))
        using (var output = new FileStream(dest, FileMode.Create, FileAccess.Write, FileShare.None))
        {
            input.CopyTo(output);
            output.Flush(true);
        }
    }
    static void ClearBackup()
    {
        if (!Directory.Exists(Backup)) return;
        foreach (string image in Images) File.Delete(Path.Combine(Backup, image));
        Directory.Delete(Backup, false);
    }
    static bool NativeInstalled()
    {
        using (var machine = Registry.LocalMachine.OpenSubKey(Machine))
        using (var arp = Registry.LocalMachine.OpenSubKey(Uninstall + "MoonWM.Machine_is1"))
            return machine != null && Same((string)machine.GetValue("Directory"), DirectoryPath) && arp != null &&
                File.Exists(Path.Combine(DirectoryPath, "unins000.exe")) && File.Exists(Path.Combine(DirectoryPath, "unins000.dat"));
    }

    static void ValidateOldImages(Receipt r)
    {
        foreach (var file in Images)
        {
            string path = Path.Combine(DirectoryPath, file);
            try { MoonTrust.Verify(path); }
            catch (CryptographicException ex) {
                throw new InvalidDataException("Windows could not verify " + file + ". Repair the legacy installation before migrating it.", ex);
            }
            using (var cert = new X509Certificate2(X509Certificate.CreateFromSignedFile(path)))
                Require(r.certificate_thumbprints.Contains(cert.Thumbprint, StringComparer.OrdinalIgnoreCase) &&
                    cert.Subject == "CN=moon code signing " + r.install_id, "The existing Moon applications do not match the legacy signing receipt.");
        }
    }
    static void Prepare(RegistryKey tx, Receipt r, byte[] bytes)
    {
        string phase = tx.GetValue("Phase") as string;
        if (phase == "committed" || phase == "clean") return;
        // The prior process stopped after Inno committed, before its post-install
        // event. A cancelled subsequent repair must retain those committed files.
        if (phase == "ready" && NativeInstalled()) { Save(tx, "Phase", "committed"); return; }
        if (phase != "ready")
        {
            Save(tx, "Receipt", bytes);
            Save(tx, "Enabled", Task(r, "read") ? 1 : 0);
            Directory.CreateDirectory(Backup);
            foreach (var image in Images) CopyDurable(Path.Combine(DirectoryPath, image), Path.Combine(Backup, image));
            Save(tx, "Phase", "ready");
        }
        Task(r, "set", false);
    }
    static void Restore(RegistryKey tx, Receipt r)
    {
        string phase = tx.GetValue("Phase") as string;
        if (phase == "committed" || phase == "clean" || NativeInstalled()) return;
        if (phase == "ready")
        {
            foreach (var image in Images)
            {
                string source = Path.Combine(Backup, image), dest = Path.Combine(DirectoryPath, image);
                if (!File.Exists(dest) || FileHash(dest) != FileHash(source)) CopyDurable(source, dest);
            }
            Task(r, "set", (int)tx.GetValue("Enabled") != 0);
            Save(tx, "Phase", "restored");
        }
        ClearBackup();
    }

    static void Finish(RegistryKey tx, Receipt r)
    {
        // The new native registration and daemon must be durable before retiring
        // any old resource. Retain the receipt in HKLM until every cleanup succeeds.
        Require(NativeInstalled(), "Repair the native Moon installation before completing migration.");
        Require((string)tx.GetValue("Phase") == "ready" || (string)tx.GetValue("Phase") == "committed",
            "The legacy migration snapshot is incomplete. Run Moon Setup again.");
        string daemon = Path.Combine(DirectoryPath, "moon.exe");
        MoonTrust.Verify(daemon);
        using (var current = new X509Certificate2(X509Certificate.CreateFromSignedFile(daemon)))
            Require(!r.certificate_thumbprints.Contains(current.Thumbprint, StringComparer.OrdinalIgnoreCase), "The legacy daemon has not yet been replaced.");
        Save(tx, "Phase", "committed");
        CheckRegistration(r, false);
        Certificates(r, false);
        if (tx.GetValue("PreferencesWritten") == null)
        {
            using (var preferences = Registry.CurrentUser.CreateSubKey(Preferences))
            {
                if (r.config_path == null) preferences.DeleteValue("LaunchConfig", false);
                else preferences.SetValue("LaunchConfig", r.config_path, RegistryValueKind.String);
                preferences.SetValue("LaunchOnStartup", (int)tx.GetValue("Enabled"), RegistryValueKind.DWord);
                preferences.Flush();
            }
            Save(tx, "PreferencesWritten", 1);
        }
        Task(r, "remove");
        RemoveShortcut(r);
        Registry.CurrentUser.DeleteSubKey(r.shell.uninstall_key, false);
        RemovePath(r.user_path);
        Certificates(r, true);
        foreach (var name in r.files.Where(f => !Images.Contains(f))) File.Delete(Path.Combine(DirectoryPath, name));
        ClearBackup();
        File.Delete(ReceiptPath);
        Save(tx, "Phase", "clean");
    }

    internal static void Run(string operation)
    {
        Require(new[] {"legacy-check", "legacy-prepare", "legacy-commit", "legacy-rollback"}.Contains(operation), "Unknown legacy migration operation.");
        bool exists = File.Exists(ReceiptPath);
        bool end = false;
        using (var existing = Registry.LocalMachine.OpenSubKey(Transaction, operation != "legacy-check"))
        {
            if (!exists && existing == null) return;
            InstallationSecurity.CheckInstallationPath();
            var recorded = existing == null ? null : existing.GetValue("Receipt") as byte[];
            string phase = existing == null ? null : existing.GetValue("Phase") as string;
            byte[] current = exists ? ReadReceipt() : null;
            if (recorded != null && current != null)
                Require(recorded.SequenceEqual(current), "The legacy installation changed during migration.");
            Require(current != null || recorded != null, "The legacy migration receipt is missing.");
            Receipt r = Parse(recorded ?? current);
            if (operation == "legacy-check" || operation == "legacy-prepare")
            {
                MoonTrust.CheckSessionJournal();
                if (phase != "committed" && phase != "clean")
                {
                    CheckRegistration(r, true);
                    Task(r, "read");
                    Certificates(r, false);
                    if (phase != "ready") ValidateOldImages(r);
                }
                if (existing == null)
                    Require(!Directory.Exists(Backup) && !File.Exists(Path.Combine(DirectoryPath, "MoonTrust.exe")) &&
                        !File.Exists(Path.Combine(DirectoryPath, "unins000.exe")), "An unrelated file occupies a native setup location.");
                if (operation == "legacy-prepare")
                {
                    using (var tx = Registry.LocalMachine.CreateSubKey(Transaction)) Prepare(tx, r, current ?? recorded);
                }
                return;
            }
            if (existing == null) return;
            if (operation == "legacy-rollback")
            {
                Restore(existing, r);
                end = phase != "committed" && phase != "clean" && !NativeInstalled();
            }
            else
            {
                if (phase != "clean") Finish(existing, r);
                end = true;
            }
        }
        if (end) Registry.LocalMachine.DeleteSubKey(Transaction, false);
    }
}
