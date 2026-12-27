using System;
using System.IO;
using System.Security.AccessControl;
using System.Security.Principal;

// Shared by the setup and update helpers. All machine writes target this protected directory.
internal static class InstallationSecurity
{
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
}
