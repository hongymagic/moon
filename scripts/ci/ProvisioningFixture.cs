// Test replacement for gh.exe. The entire fake API lives in a temporary directory.
using System;
using System.IO;
using System.Security.Cryptography;

internal static class ProvisioningFixture
{
    const string Endpoint = "/repos/hongymagic/moon/environments";
    const string EnvironmentUrl = Endpoint + "/moon-updates";
    const string Policies = EnvironmentUrl + "/deployment-branch-policies";
    const string Secret = "MOON_UPDATE_SIGNING_KEY";

    static void List(string name, string item)
    {
        Console.WriteLine("[{\"total_count\":" + (item == "" ? "0" : "1") + ",\"" + name + "\":[" + item + "]}]");
    }

    static int Main(string[] args)
    {
        Directory.SetCurrentDirectory(AppDomain.CurrentDomain.BaseDirectory);
        File.AppendAllText("calls", ".");
        string mode = File.ReadAllText("mode");
        string command = String.Join(" ", args);
        if (command == "secret set " + Secret + " --repo github.com/hongymagic/moon --env moon-updates")
        {
            File.AppendAllText("writes", ".");
            string pem = Console.In.ReadToEnd();
            Console.Error.Write(pem); // The caller must also suppress a failing client's output.
            Console.Write(pem);
            if (mode == "rejected" || File.Exists("secret")) return 1;
            byte[] key = Convert.FromBase64String(pem.Replace("-----BEGIN PRIVATE KEY-----", "").Replace("-----END PRIVATE KEY-----", ""));
            using (var sha = SHA256.Create())
                if (Convert.ToBase64String(sha.ComputeHash(key)) != File.ReadAllText("digest")) return 2;
            File.WriteAllText("secret", "");
            return 0;
        }
        const string prefix = "api --hostname github.com -H X-GitHub-Api-Version: 2026-03-10 ";
        if (!command.StartsWith(prefix, StringComparison.Ordinal)) return 3;
        switch (command.Substring(prefix.Length))
        {
            case Endpoint + " --paginate --slurp":
                List("environments", File.Exists("environment") ? "{\"name\":\"moon-updates\"}" : "");
                break;
            case EnvironmentUrl + " -X PUT -F deployment_branch_policy[protected_branches]=false -F deployment_branch_policy[custom_branch_policies]=true":
                if (File.Exists("environment")) return 4;
                File.WriteAllText("environment", "");
                Console.WriteLine("{}");
                break;
            case EnvironmentUrl:
                if (!File.Exists("environment")) return 5;
                string policy = mode == "unrestricted" ? "null" : "{\"protected_branches\":false,\"custom_branch_policies\":true}";
                Console.WriteLine("{\"name\":\"moon-updates\",\"protection_rules\":[],\"deployment_branch_policy\":" + policy + "}");
                break;
            case Policies + " --paginate --slurp":
                string rule = mode == "tag" ? "{\"name\":\"main\",\"type\":\"tag\"}" : "{\"name\":\"main\",\"type\":\"branch\"}";
                List("branch_policies", File.Exists("policy") ? rule : "");
                break;
            case Policies + " -X POST -f name=main -f type=branch":
                if (File.Exists("policy")) return 6;
                File.WriteAllText("policy", "");
                Console.WriteLine("{}");
                break;
            case EnvironmentUrl + "/secrets --paginate --slurp":
                if (!File.Exists("policy") || mode == "denied") return 7;
                List("secrets", File.Exists("secret") ? "{\"name\":\"" + Secret + "\"}" : "");
                break;
            default: return 8;
        }
        return 0;
    }
}
