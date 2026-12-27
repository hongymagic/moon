using System;
using System.IO;

// Compiled only in an isolated copy of the build tree. The shipped client
// has no test key, local feed path, alternate origin or runtime test switch.
internal static class UpdateTransport
{
    internal static void Download(string source, Stream output, long limit)
    {
        if (!UpdateFeed.Allowed(new Uri(source))) throw new InvalidDataException("Unexpected update origin");
        string name = Path.GetFileName(new Uri(source).AbsolutePath);
        string file = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, ".feed", name);
        using (var input = File.OpenRead(file))
        {
            if (input.Length > limit) throw new InvalidDataException("Oversized fixture");
            input.CopyTo(output);
        }
    }
}
