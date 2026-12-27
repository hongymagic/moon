using System;
using System.Diagnostics;
using System.IO;
using System.Net;

// Windows 11 includes .NET Framework 4.8 or later. An unversioned csc
// executable otherwise defaults to the legacy SSL 3.0 / TLS 1.0 policy.
[assembly: System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]

internal static class UpdateTransport
{
    internal static void Download(string source, Stream output, long limit)
    {
        ServicePointManager.CheckCertificateRevocationList = true;
        var url = new Uri(source);
        var elapsed = Stopwatch.StartNew();
        for (int hop = 0; hop < 6 && UpdateFeed.Allowed(url); ++hop)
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
