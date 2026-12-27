using Microsoft.Win32;
using System;
using System.IO;
using System.Security.AccessControl;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;

// Shared by the setup and update helpers. All machine writes target this protected directory.
internal static class InstallationSecurity
{
    internal const string RegistryPath = @"SOFTWARE\MoonWM\LocalSigning";
    internal const string SubjectPrefix = "CN=Moon UIAccess ";
    static readonly string ProgramFiles = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
    internal static readonly string InstallDirectory = Path.Combine(ProgramFiles, "Moon");

    static bool TrustedOwner(SecurityIdentifier sid)
    {
        return sid.IsWellKnown(WellKnownSidType.LocalSystemSid) ||
               sid.IsWellKnown(WellKnownSidType.BuiltinAdministratorsSid) ||
               sid.Value == "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"; // TrustedInstaller
    }

    internal static void CheckAccess(FileSystemInfo item)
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

    internal static void RemoveReceipt(RegistryKey receipts, X509Store roots, string name)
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

    // Once a live update is accepted or reverted, retain only the signer of
    // the active daemon. Only certificates with a matching Moon receipt qualify.
    internal static void RetirePreviousSigners(bool pendingOnly = false)
    {
        using (var receipts = Registry.LocalMachine.OpenSubKey(RegistryPath, true))
        {
            if (receipts == null || (pendingOnly && receipts.GetValue("Pending") == null)) return;
            string daemon = Path.Combine(InstallDirectory, "moon.exe");
            if (pendingOnly && !File.Exists(daemon)) return;
            string keep;
            using (var signer = new X509Certificate2(X509Certificate.CreateFromSignedFile(daemon)))
                keep = signer.Thumbprint;
            using (var roots = new X509Store(StoreName.Root, StoreLocation.LocalMachine))
            {
                roots.Open(OpenFlags.ReadWrite | OpenFlags.OpenExistingOnly);
                foreach (string name in receipts.GetValueNames())
                    if (name != "Pending" && name != keep) RemoveReceipt(receipts, roots, name);
            }
            receipts.DeleteValue("Pending", false);
            if (receipts.ValueCount != 0) return;
        }
        Registry.LocalMachine.DeleteSubKey(RegistryPath, false);
    }
}
