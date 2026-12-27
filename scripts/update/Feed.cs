using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Net;
using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;
using System.Security.Cryptography;
using System.Text.RegularExpressions;

// The outer object is untrusted. Verify the original bytes before decoding the
// release. No URL, installer switches or destination are supplied by the feed.
[DataContract]
internal sealed class UpdateFeed
{
    internal const int MaxMetadata = 32768;
    const long MaxFile = 128L * 1024 * 1024;
    const string Origin = "https://github.com/hongymagic/moon/releases/";
    internal const string Latest = Origin + "latest/download/moon-update-v1.json";

    [DataContract]
    sealed class Envelope
    {
        [DataMember(IsRequired = true)] internal string payload { get; private set; }
        [DataMember(IsRequired = true)] internal string signature { get; private set; }
    }

    [DataContract]
    internal sealed class Asset
    {
        [DataMember(IsRequired = true)] internal string name { get; private set; }
        [DataMember(IsRequired = true)] internal long bytes { get; private set; }
        [DataMember(IsRequired = true)] internal string sha256 { get; private set; }
    }

    [DataMember(IsRequired = true)] internal int schema { get; private set; }
    [DataMember(IsRequired = true)] internal string product { get; private set; }
    [DataMember(IsRequired = true)] internal string channel { get; private set; }
    [DataMember(IsRequired = true)] internal string version { get; private set; }
    [DataMember(IsRequired = true)] internal int sequence { get; private set; }
    [DataMember(IsRequired = true)] internal string commit { get; private set; }
    [DataMember(IsRequired = true)] internal string issued { get; private set; }
    [DataMember(IsRequired = true)] internal string expires { get; private set; }
    [DataMember(IsRequired = true)] internal Asset[] assets { get; private set; }

    static T Decode<T>(byte[] bytes) where T : class
    {
        if (bytes.Length == 0 || bytes.Length > MaxMetadata) throw new InvalidDataException("Metadata size");
        using (var input = new MemoryStream(bytes, false))
        {
            var serializer = new DataContractJsonSerializer(typeof(T),
                new DataContractJsonSerializerSettings { MaxItemsInObjectGraph = 96, IgnoreExtensionDataObject = true });
            var value = serializer.ReadObject(input) as T;
            if (value == null) throw new InvalidDataException("Missing feed");
            return value;
        }
    }

    static DateTime Utc(string text)
    {
        return DateTime.ParseExact(text, "yyyy-MM-dd'T'HH:mm:ss'Z'", CultureInfo.InvariantCulture,
            DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal);
    }

    string Name(string architecture, bool machine)
    {
        return "moon-" + version + "-windows-" + architecture + (machine ? "-uiaccess.exe" : "-user-setup.exe");
    }

    internal Asset Selected()
    {
        string expected = Name(UpdateBuild.Architecture, UpdateBuild.Protected);
        return Array.Find(assets, asset => asset.name == expected);
    }

    internal static UpdateFeed Verify(byte[] envelope, DateTime now)
    {
        var input = Decode<Envelope>(envelope);
        var data = Convert.FromBase64String(input.payload);
        var signature = Convert.FromBase64String(input.signature);
        using (var rsa = new RSACng())
        {
            rsa.ImportParameters(new RSAParameters {
                Modulus = Convert.FromBase64String(UpdateBuild.Modulus), Exponent = new byte[] { 1, 0, 1 }
            });
            if (signature.Length != 384 ||
                !rsa.VerifyData(data, signature, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1))
                throw new CryptographicException("Update signature");
        }
        var feed = Decode<UpdateFeed>(data);
        DateTime start = Utc(feed.issued), end = Utc(feed.expires), date;
        if (feed.schema != 1 || feed.channel != "stable" || feed.product != "Moon" ||
            feed.sequence <= 0 || !Regex.IsMatch(feed.commit, @"\A[0-9a-f]{40}\z") ||
            !Regex.IsMatch(feed.version, @"\A[0-9]{4}\.[0-9]{2}\.[0-9]{2}-(0|[1-9][0-9]{0,4})\z") ||
            !DateTime.TryParseExact(feed.version.Substring(0, 10), "yyyy.MM.dd",
                CultureInfo.InvariantCulture, DateTimeStyles.None, out date) ||
            int.Parse(feed.version.Substring(11), CultureInfo.InvariantCulture) > 65535 ||
            start > now.AddMinutes(5) || end <= now || end <= start || end > start.AddDays(90) ||
            feed.assets == null || feed.assets.Length != 4)
            throw new InvalidDataException("Invalid or expired release");
        var names = new HashSet<string>(StringComparer.Ordinal);
        foreach (var arch in new[] { "x64", "arm64" })
            foreach (var machine in new[] { true, false }) names.Add(feed.Name(arch, machine));
        foreach (var item in feed.assets)
        {
            if (item == null || !names.Remove(item.name) || item.bytes <= 0 || item.bytes > MaxFile ||
                !Regex.IsMatch(item.sha256, @"\A[0-9a-f]{64}\z"))
                throw new InvalidDataException("Invalid release asset");
        }
        return feed;
    }

    internal string AssetUrl()
    {
        return Origin + "download/" + version + "/" + Selected().name;
    }

    internal void CheckFile(Stream input)
    {
        Asset file = Selected();
        if (input.Length != file.bytes) throw new InvalidDataException("Truncated installer");
        using (var hash = SHA256.Create())
        {
            string actual = BitConverter.ToString(hash.ComputeHash(input)).Replace("-", "").ToLowerInvariant();
            if (actual != file.sha256) throw new InvalidDataException("Installer checksum");
        }
    }

    internal static bool Allowed(Uri uri)
    {
        return uri.Scheme == Uri.UriSchemeHttps && uri.IsDefaultPort && uri.UserInfo.Length == 0 &&
            (uri.Host == "github.com" || uri.Host == "release-assets.githubusercontent.com" ||
             uri.Host == "objects.githubusercontent.com");
    }

    internal static void Download(string source, Stream output, long limit)
    {
        ServicePointManager.CheckCertificateRevocationList = true;
        var url = new Uri(source);
        var elapsed = Stopwatch.StartNew();
        for (int hop = 0; hop < 6 && Allowed(url); ++hop)
        {
            var request = (HttpWebRequest)WebRequest.Create(url);
            request.AllowAutoRedirect = false;
            request.UserAgent = "Moon-Updater/1";
            request.UseDefaultCredentials = false;
            request.Timeout = 20000;
            request.ReadWriteTimeout = 20000;
            using (var response = (HttpWebResponse)request.GetResponse())
            {
                int code = (int)response.StatusCode;
                if (code == 301 || code == 302 || code == 303 || code == 307 || code == 308)
                {
                    url = new Uri(url, response.Headers["Location"]);
                    continue;
                }
                if (code != 200 || response.ContentLength > limit) throw new InvalidDataException("Download response");
                using (Stream input = response.GetResponseStream())
                {
                    var buffer = new byte[65536];
                    int count;
                    while ((count = input.Read(buffer, 0, buffer.Length)) != 0)
                    {
                        limit -= count;
                        if (limit < 0 || elapsed.Elapsed > TimeSpan.FromMinutes(5))
                            throw new InvalidDataException("Download limit");
                        output.Write(buffer, 0, count);
                    }
                    return;
                }
            }
        }
        throw new InvalidDataException("Unexpected redirect");
    }
}
