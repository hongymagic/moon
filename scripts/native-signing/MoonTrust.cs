using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;

// Invoked synchronously by the native installer. All destinations are fixed.
[assembly: DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
internal static class MoonTrust
{
    const string RegistryPath = @"SOFTWARE\MoonWM\LocalSigning";
    const string SubjectPrefix = "CN=Moon UIAccess ";
    const string CodeSigning = "1.3.6.1.5.5.7.3.3";
    static readonly string ProgramFiles = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
    static readonly string InstallDirectory = Path.Combine(ProgramFiles, "Moon");

    static bool TrustedOwner(SecurityIdentifier sid)
    {
        return sid.IsWellKnown(WellKnownSidType.LocalSystemSid) ||
               sid.IsWellKnown(WellKnownSidType.BuiltinAdministratorsSid) ||
               sid.Value == "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"; // TrustedInstaller
    }

    static void CheckAccess(FileSystemInfo item)
    {
        if ((item.Attributes & FileAttributes.ReparsePoint) != 0)
            throw new IOException("Remove the link at " + item.FullName + " before installing.");
        var directory = item as DirectoryInfo;
        FileSystemSecurity acl = directory == null ? (FileSystemSecurity)((FileInfo)item).GetAccessControl()
                                                    : directory.GetAccessControl();
        if (!TrustedOwner((SecurityIdentifier)acl.GetOwner(typeof(SecurityIdentifier))))
            throw new IOException("Windows administrators must own " + item.FullName);
        var raw = new RawSecurityDescriptor(acl.GetSecurityDescriptorBinaryForm(), 0);
        if (raw.DiscretionaryAcl == null) throw new IOException("Missing access rules on " + item.FullName);
        foreach (GenericAce ace in raw.DiscretionaryAcl)
        {
            var rule = ace as QualifiedAce;
            if (rule == null) throw new IOException("Unrecognized access rule on " + item.FullName);
            if (rule.AceQualifier != AceQualifier.AccessAllowed || TrustedOwner(rule.SecurityIdentifier)) continue;
            if ((rule.AceFlags & AceFlags.InheritOnly) != 0 &&
                rule.SecurityIdentifier.IsWellKnown(WellKnownSidType.CreatorOwnerSid)) continue;
            const int writable = (int)(FileSystemRights.Write | FileSystemRights.Delete |
                FileSystemRights.DeleteSubdirectoriesAndFiles | FileSystemRights.ChangePermissions |
                FileSystemRights.TakeOwnership) | 0x50000000; // GENERIC_ALL | GENERIC_WRITE
            if ((rule.AccessMask & writable) != 0) throw new IOException("Remove non-administrator write access to " + item.FullName);
        }
    }

    static void CheckTree(FileSystemInfo item)
    {
        CheckAccess(item);
        var directory = item as DirectoryInfo;
        if (directory != null)
            foreach (var child in directory.EnumerateFileSystemInfos()) CheckTree(child);
    }

    internal static void CheckInstallationPath()
    {
        CheckAccess(new DirectoryInfo(ProgramFiles));
        // Enumerating the directory entry also detects dangling reparse points.
        foreach (var item in new DirectoryInfo(ProgramFiles).EnumerateFileSystemInfos("Moon"))
            CheckTree(item);
    }

    [DllImport("wtsapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool WTSQuerySessionInformation(IntPtr server, int session, int info, out IntPtr value, out int bytes);
    [DllImport("wtsapi32.dll")] static extern void WTSFreeMemory(IntPtr value);
    [DllImport("user32.dll")] static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern SafeProcessHandle OpenProcess(uint access, bool inherit, uint process);
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool OpenProcessToken(SafeProcessHandle process, uint access, out SafeAccessTokenHandle token);
    [DllImport("shell32.dll", ExactSpelling = true)]
    static extern int SHGetKnownFolderPath(ref Guid folder, uint flags, SafeAccessTokenHandle token, out IntPtr path);

    static string SessionField(int session, int field)
    {
        IntPtr value;
        int bytes;
        if (!WTSQuerySessionInformation(IntPtr.Zero, session, field, out value, out bytes))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Windows could not identify the desktop account.");
        try { return bytes < 2 ? "" : Marshal.PtrToStringUni(value); }
        finally { WTSFreeMemory(value); }
    }

    static void CheckJournal(string localData, int session)
    {
        if (String.IsNullOrEmpty(localData)) throw new IOException("Windows could not locate the desktop account's local application data.");
        var journal = Path.Combine(localData, "moon", "journal-v1-session" + session + ".json");
        try { File.GetAttributes(journal); }
        catch (FileNotFoundException) { return; }
        catch (DirectoryNotFoundException) { return; }
        throw new IOException("Moon has a window recovery record. Open Moon from Start in the desktop account, then choose Exit from its tray menu to restore your windows before continuing.");
    }

    internal static void CheckSessionJournal()
    {
        int session;
        using (var process = Process.GetCurrentProcess()) session = process.SessionId;
        var user = session == 0 ? "" : SessionField(session, 5); // WTSUserName
        var desktop = String.IsNullOrEmpty(user) ? null :
            (SecurityIdentifier)new NTAccount(SessionField(session, 7), user).Translate(typeof(SecurityIdentifier));
        using (var current = WindowsIdentity.GetCurrent())
        {
            if (desktop == null || desktop.Equals(current.User))
            {
                CheckJournal(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), session);
                return;
            }
        }
        // A different account approved UAC. Inspect only the interactive user's
        // own recovery file, with their token and their known-folder mapping.
        uint pid;
        GetWindowThreadProcessId(GetShellWindow(), out pid);
        using (var shell = OpenProcess(0x1000, false, pid)) // PROCESS_QUERY_LIMITED_INFORMATION
        {
            SafeAccessTokenHandle token;
            if (shell.IsInvalid || !OpenProcessToken(shell, 0x000e, out token)) // QUERY | DUPLICATE | IMPERSONATE
                throw new IOException("Open File Explorer in the desktop account, then retry so Moon can check its window recovery record.");
            using (token)
            using (var identity = new WindowsIdentity(token.DangerousGetHandle()))
            {
                if (!desktop.Equals(identity.User)) throw new IOException("Windows could not verify the desktop account.");
                WindowsIdentity.RunImpersonated(token, delegate {
                    var folder = new Guid("F1B32785-6FBA-4FCF-9D55-7B8E7F157091"); // FOLDERID_LocalAppData
                    IntPtr path;
                    int status = SHGetKnownFolderPath(ref folder, 0, token, out path);
                    try { Marshal.ThrowExceptionForHR(status); CheckJournal(Marshal.PtrToStringUni(path), session); }
                    finally { Marshal.FreeCoTaskMem(path); }
                });
            }
        }
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct SignInfo
    {
        public uint Size, SubjectType;
        public string FileName;
        public uint CertificateType;
        public IntPtr Certificate, Timestamp;
        public uint Additional;
        public IntPtr Extended;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct SignOptions
    {
        public uint Size, Attributes;
        public IntPtr Description, MoreInformation;
        [MarshalAs(UnmanagedType.LPStr)] public string HashOid;
        public IntPtr Display, Store, Authenticated, Unauthenticated;
    }
    [DllImport("cryptui.dll", SetLastError = true, ExactSpelling = true)]
    private static extern bool CryptUIWizDigitalSign(uint flags, IntPtr parent, IntPtr title,
        ref SignInfo info, IntPtr context);

    internal static void Sign(string file, X509Certificate2 signer)
    {
        var options = new SignOptions { Size = (uint)Marshal.SizeOf(typeof(SignOptions)), HashOid = "2.16.840.1.101.3.4.2.1" };
        IntPtr memory = Marshal.AllocHGlobal((int)options.Size);
        try
        {
            Marshal.StructureToPtr(options, memory, false);
            var info = new SignInfo {
                Size = (uint)Marshal.SizeOf(typeof(SignInfo)), SubjectType = 1, FileName = file,
                CertificateType = 1, Certificate = signer.Handle, Extended = memory
            };
            if (!CryptUIWizDigitalSign(1, IntPtr.Zero, IntPtr.Zero, ref info, IntPtr.Zero))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Windows could not sign the Moon executable.");
            GC.KeepAlive(signer);
        }
        finally
        {
            Marshal.DestroyStructure(memory, typeof(SignOptions));
            Marshal.FreeHGlobal(memory);
        }
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct TrustFile
    {
        public uint Size;
        public string Name;
        public IntPtr Handle, Subject;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct TrustData
    {
        public uint Size;
        public IntPtr Policy, Client;
        public uint Ui, Revocation, Choice;
        public IntPtr File;
        public uint StateAction;
        public IntPtr State, Url;
        public uint Flags, Context;
        public IntPtr SignatureSettings;
    }
    [DllImport("wintrust.dll", ExactSpelling = true)]
    private static extern int WinVerifyTrust(IntPtr window, ref Guid policy, ref TrustData data);

    internal static void Verify(string file, bool localSigner = false)
    {
        var info = new TrustFile { Size = (uint)Marshal.SizeOf(typeof(TrustFile)), Name = file };
        IntPtr memory = Marshal.AllocHGlobal((int)info.Size);
        try
        {
            Marshal.StructureToPtr(info, memory, false);
            var data = new TrustData {
                Size = (uint)Marshal.SizeOf(typeof(TrustData)), Ui = 2, Choice = 1, File = memory,
                // The locally generated leaf has no online dependencies. Let
                // Windows build a publisher chain under its normal policy.
                Flags = localSigner ? 0x1000u : 0u
            };
            var policy = new Guid("00AAC56B-CD44-11d0-8CC2-00C04FC295EE");
            int status = WinVerifyTrust(new IntPtr(-1), ref policy, ref data);
            if (status != 0) throw new CryptographicException(status);
        }
        finally
        {
            Marshal.DestroyStructure(memory, typeof(TrustFile));
            Marshal.FreeHGlobal(memory);
        }
    }

    internal static X509Certificate2 CreateSigner(RSA key)
    {
        var request = new CertificateRequest(SubjectPrefix + Guid.NewGuid().ToString("N"), key,
            HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
        request.CertificateExtensions.Add(new X509BasicConstraintsExtension(false, false, 0, true));
        request.CertificateExtensions.Add(new X509KeyUsageExtension(X509KeyUsageFlags.DigitalSignature, true));
        request.CertificateExtensions.Add(new X509EnhancedKeyUsageExtension(new OidCollection { new Oid(CodeSigning) }, true));
        return request.CreateSelfSigned(DateTimeOffset.UtcNow.AddMinutes(-5), DateTimeOffset.UtcNow.AddYears(3));
    }

    static void RemoveReceipt(RegistryKey receipts, X509Store roots, string name)
    {
        var bytes = receipts.GetValue(name) as byte[];
        if (bytes == null) throw new InvalidDataException("Unreadable Moon signing receipt.");
        using (var cert = new X509Certificate2(bytes))
        {
            if (cert.Thumbprint != name || !cert.Subject.StartsWith(SubjectPrefix, StringComparison.Ordinal))
                throw new InvalidDataException("Mismatched Moon signing receipt.");
            roots.Remove(cert);
        }
        receipts.DeleteValue(name);
        receipts.Flush();
    }

    static void Stage(RegistryKey receipts, X509Store roots)
    {
        string directory = AppDomain.CurrentDomain.BaseDirectory;
        string daemon = Path.Combine(directory, "moon.exe");
        CheckAccess(new DirectoryInfo(directory));
        CheckAccess(new FileInfo(daemon));
        using (var hash = SHA256.Create())
        using (var stream = File.OpenRead(daemon))
        {
            string digest = BitConverter.ToString(hash.ComputeHash(stream)).Replace("-", "");
            if (digest != Payload.Sha256) throw new InvalidDataException("The extracted Moon executable differs from the setup payload.");
        }
        using (var key = new RSACng(3072))
        using (var signer = CreateSigner(key))
        using (var leaf = new X509Certificate2(signer.RawData))
        {
            Sign(daemon, signer);
            // Record exact public bytes before changing machine trust. The signing key
            // is ephemeral and is never installed in a certificate store.
            receipts.SetValue(leaf.Thumbprint, leaf.RawData, RegistryValueKind.Binary);
            receipts.SetValue("Pending", leaf.Thumbprint);
            receipts.Flush();
            try
            {
                roots.Add(leaf);
                Verify(daemon, true);
            }
            catch
            {
                RemoveReceipt(receipts, roots, leaf.Thumbprint);
                receipts.DeleteValue("Pending", false);
                throw;
            }
        }
    }

    static void Run(string operation)
    {
        if (!Environment.Is64BitProcess) throw new PlatformNotSupportedException("Use the 64-bit Moon installer.");
        if (operation.StartsWith("legacy-", StringComparison.Ordinal))
        {
            LegacyMigration.Run(operation);
            return;
        }
        if (operation == "check") { CheckInstallationPath(); return; }
        if (operation == "verify-publisher")
        {
            Verify(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "moon.exe"));
            return;
        }
        if (operation != "stage" && operation != "commit" && operation != "remove" && operation != "rollback")
            throw new ArgumentException("Unknown Moon setup operation.");
        if (operation == "remove") CheckSessionJournal();
        string keep = null;
        if (operation != "remove")
        {
            string daemon = Path.Combine(InstallDirectory, "moon.exe");
            if (operation == "commit") Verify(daemon);
            // A cancelled repair can encounter the signer of a previous, interrupted
            // setup. Keep its trust if that signed executable is still installed.
            if (File.Exists(daemon))
            {
                try
                {
                    using (var signer = new X509Certificate2(X509Certificate.CreateFromSignedFile(daemon)))
                        keep = signer.Thumbprint;
                }
                catch (CryptographicException) { if (operation == "commit") throw; }
            }
        }
        using (var receipts = operation == "stage" ? Registry.LocalMachine.CreateSubKey(RegistryPath)
                                                    : Registry.LocalMachine.OpenSubKey(RegistryPath, true))
        {
            if (receipts == null) return;
            using (var roots = new X509Store(StoreName.Root, StoreLocation.LocalMachine))
            {
                roots.Open(OpenFlags.ReadWrite | OpenFlags.OpenExistingOnly);
                string pending = receipts.GetValue("Pending") as string;
                foreach (string name in receipts.GetValueNames())
                {
                    bool pendingOnly = operation == "stage" || operation == "rollback";
                    if (name == "Pending" || name == keep || (pendingOnly && name != pending)) continue;
                    RemoveReceipt(receipts, roots, name);
                }
                receipts.DeleteValue("Pending", false);
                if (operation == "stage") { Stage(receipts, roots); return; }
                if (receipts.ValueCount != 0) return;
            }
        }
        Registry.LocalMachine.DeleteSubKey(RegistryPath, false);
    }

    private static int Main(string[] args)
    {
        try
        {
            if (args.Length != 1) throw new ArgumentException("Expected one Moon setup operation.");
            Run(args[0]);
            return 0;
        }
        catch (Exception e)
        {
            var native = e as Win32Exception;
            int code = native == null ? e.HResult : native.NativeErrorCode;
            Console.Error.WriteLine("Moon Setup: " + e.Message + " (0x" + code.ToString("X8") + ")");
            return 1;
        }
    }
}
