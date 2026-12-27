// Runs with .NET Framework, just like the installed updater. No Windows tasks,
// downloads or applications are started. Only the test build defines these fields.
using System;
using System.Globalization;
using System.IO;
using System.Security.Cryptography;
using System.Text;

internal static class UpdateBuild
{
    internal static string Architecture;
    internal static string Modulus;
    internal static bool Protected;

    static void Require(bool condition, string message)
    {
        if (!condition) throw new InvalidDataException(message);
    }

    static void Reject<T>(Action check) where T : Exception
    {
        try { check(); }
        catch (T) { return; }
        throw new Exception("Expected " + typeof(T).Name);
    }

    static void CheckAsset(UpdateFeed release, string directory)
    {
        string expected = "moon-2026.12.06-0-windows-" + Architecture + (Protected ? "-uiaccess.exe" : "-user-setup.exe");
        Require(release.AssetUrl() == "https://github.com/hongymagic/moon/releases/download/2026.12.06-0/" + expected,
            "Incorrect version, edition or architecture");
        byte[] bytes = File.ReadAllBytes(Path.Combine(directory, expected));
        using (var input = new MemoryStream(bytes, false))
        {
            release.CheckFile(input);
            input.Position = 0;
            bytes[0] ^= 1;
            Reject<InvalidDataException>(() => release.CheckFile(input));
        }
        using (var shortFile = new MemoryStream(bytes, 0, bytes.Length - 1, false))
            Reject<InvalidDataException>(() => release.CheckFile(shortFile));
    }

    // Re-sign malformed metadata with an ephemeral key to exercise semantic
    // validation separately from the signature check.
    static byte[] Signed(RSA key, string json)
    {
        var bytes = Encoding.UTF8.GetBytes(json);
        var signature = key.SignData(bytes, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
        string envelope = "{\"payload\":\"" + Convert.ToBase64String(bytes) +
                          "\",\"signature\":\"" + Convert.ToBase64String(signature) + "\"}";
        return Encoding.UTF8.GetBytes(envelope);
    }

    static void Test(string directory, string modulus)
    {
        Require(System.Net.ServicePointManager.SecurityProtocol == System.Net.SecurityProtocolType.SystemDefault,
            "Moon must use the OS TLS policy for GitHub releases.");
        Modulus = modulus;
        byte[] envelope = File.ReadAllBytes(Path.Combine(directory, "moon-update-v1.json"));
        var release = UpdateFeed.Verify(envelope, DateTime.UtcNow);
        Require(release.version == "2026.12.06-0" && release.sequence == 43 &&
            release.commit == "28b200f139a2333e3b1fac0d8733b927108cd8c2", "Unexpected identity");
        foreach (var arch in new[] { "x64", "arm64" })
        foreach (var machine in new[] { true, false })
        {
            Architecture = arch;
            Protected = machine;
            CheckAsset(release, directory);
        }

        DateTime issued = DateTime.Parse(release.issued, CultureInfo.InvariantCulture, DateTimeStyles.AdjustToUniversal);
        DateTime expires = issued.AddDays(90);
        UpdateFeed.Verify(envelope, issued.AddMinutes(-5));
        UpdateFeed.Verify(envelope, expires.AddSeconds(-1));
        Reject<InvalidDataException>(() => UpdateFeed.Verify(envelope, issued.AddMinutes(-6)));
        Reject<InvalidDataException>(() => UpdateFeed.Verify(envelope, expires));
        Reject<InvalidDataException>(() => UpdateFeed.Verify(new byte[UpdateFeed.MaxMetadata+1], issued));

        // Alter a single base64 digit without making the envelope invalid JSON.
        byte[] invalid = (byte[])envelope.Clone();
        const string prefix = "{\"payload\":\"";
        Require(Encoding.UTF8.GetString(envelope).StartsWith(prefix, StringComparison.Ordinal), "Envelope framing");
        invalid[prefix.Length] = (byte)'A';
        Reject<CryptographicException>(() => UpdateFeed.Verify(invalid, issued));

        string json = File.ReadAllText(Path.Combine(directory, "payload.json"));
        using (var other = new RSACng(3072))
        {
            Modulus = Convert.ToBase64String(other.ExportParameters(false).Modulus);
            Reject<CryptographicException>(() => UpdateFeed.Verify(envelope, issued));
            UpdateFeed.Verify(Signed(other, json), issued);
            foreach (string changed in new[] {
                json.Replace("stable", "preview"), json.Replace("Moon", "Other"),
                json.Replace("\"sequence\":43", "\"sequence\":0"),
                json.Replace("2026.12.06-0", "2026.02.30-0"),
                json.Replace("windows-arm64", "windows-x64"),
                json.Replace("uiaccess.exe", "arbitrary.exe"),
                json.Replace(release.assets[0].sha256, "bad"),
                json.Replace(release.expires, expires.AddSeconds(1).ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", CultureInfo.InvariantCulture))
            })
                Reject<InvalidDataException>(() => UpdateFeed.Verify(Signed(other, changed), issued));
        }

        Require(UpdateFeed.Allowed(new Uri(UpdateFeed.Latest)), "Blocked official update endpoint");
        Require(UpdateFeed.Allowed(new Uri("https://release-assets.githubusercontent.com/test")), "Blocked asset host");
        foreach (var uri in new[] { "http://github.com/", "https://github.com:81/", "https://github.com.invalid/",
                                    "file:///test", "https://account@github.com/" })
            Require(!UpdateFeed.Allowed(new Uri(uri)), "Unsafe redirect accepted");
    }

    static int Main(string[] args)
    {
        try
        {
            Test(args[0], args[1]);
            Console.WriteLine("Verified Moon's signed update feed, four targets, expiry, redirect and tamper checks.");
            return 0;
        }
        catch (Exception error)
        {
            Console.Error.WriteLine(error);
            return 1;
        }
    }
}
