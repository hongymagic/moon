using System;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Principal;

internal static class Schedule
{
    internal const int TaskMinutes = 15;
    const int CheckMinutes = 30;

    internal static string NextCheck(DateTime started)
    {
        return started.AddMinutes(CheckMinutes).Ticks.ToString(CultureInfo.InvariantCulture);
    }

    internal static bool IsDue(DateTime now, string deadline, string status)
    {
        long next;
        if (!long.TryParse(deadline, NumberStyles.None, CultureInfo.InvariantCulture, out next) ||
            next <= now.Ticks) return true;
        long remaining = next - now.Ticks;
        if (status == "current")
        {
            // Two task starts can be a few seconds short of 30 minutes. Missing
            // that wake would add 15 minutes. Discard old six-hour deadlines too.
            return remaining <= TimeSpan.TicksPerMinute || remaining > TimeSpan.FromMinutes(CheckMinutes).Ticks;
        }
        // Keep the existing clock rollback guard and never shorten a retry.
        return remaining > TimeSpan.FromHours(7).Ticks;
    }

    internal static string Name()
    {
        return "MoonWM.Update." + (UpdateBuild.Protected ? "Machine" : WindowsIdentity.GetCurrent().User.Value);
    }

    // Settings never receives write access to the recurring SYSTEM task.
    // Give interactive users read/execute on a separate, argument-free
    // request. Neither task substitutes caller data into its action.
    internal const string InstallTask = "MoonWM.UpdateNow.Machine";

    internal static void Configure(string directory, bool enabled)
    {
        ConfigureTask(directory, enabled, false);
        if (UpdateBuild.Protected) ConfigureTask(directory, enabled, true);
    }

    // Live installs preserve the existing schedule. Add the on-demand action
    // when an installation from before Settings could request updates migrates.
    internal static void EnsureInstallTask(string directory)
    {
        if (UpdateBuild.Protected && UpdateBuild.Sequence != "0")
            ConfigureTask(directory, true, true);
    }

    static void ConfigureTask(string directory, bool enabled, bool onDemand)
    {
        bool machine = UpdateBuild.Protected;
        string account = machine ? "S-1-5-18" : WindowsIdentity.GetCurrent().User.Value;
        string name = onDemand ? InstallTask : Name();
        string operation = onDemand ? "install" : "check";
        string file = Path.Combine(directory, "MoonUpdate.exe");
        dynamic scheduler = Activator.CreateInstance(Type.GetTypeFromProgID("Schedule.Service", true));
        scheduler.Connect();
        dynamic folder = scheduler.GetFolder(@"\");
        dynamic previous = null;
        try { previous = folder.GetTask(name); }
        catch (COMException ex) { if ((uint)ex.HResult != 0x80070002u) throw; }
        catch (FileNotFoundException) { }
        if (previous != null)
        {
            dynamic actions = previous.Definition.Actions;
            if (actions.Count != 1 || actions[1].Type != 0 ||
                !String.Equals((string)actions[1].Path, file, StringComparison.OrdinalIgnoreCase) ||
                (onDemand && !String.Equals((string)actions[1].WorkingDirectory, directory, StringComparison.OrdinalIgnoreCase)) ||
                (string)actions[1].Arguments != operation)
                throw new InvalidOperationException("Another task uses Moon's update task name.");
            if (!enabled) folder.DeleteTask(name, 0);
            // Do not reset an administrator's choice to disable the task,
            // or replace the task that launched this very installer.
            if (onDemand) return;
        }
        if (!enabled) return;
        dynamic definition = scheduler.NewTask(0);
        definition.RegistrationInfo.Description = onDemand ?
            "Install the latest signed Moon update when requested from Settings." :
            "Check for signed Moon updates and recover interrupted installations.";
        definition.Principal.UserId = account;
        int logon = machine ? 5 : 3; // ServiceAccount or InteractiveToken
        definition.Principal.LogonType = logon;
        definition.Principal.RunLevel = machine ? 1 : 0;
        definition.Settings.StartWhenAvailable = true;
        definition.Settings.DisallowStartIfOnBatteries = false;
        definition.Settings.StopIfGoingOnBatteries = false;
        definition.Settings.MultipleInstances = 2; // IgnoreNew
        definition.Settings.ExecutionTimeLimit = "PT12M";
        definition.Settings.AllowDemandStart = true;
        if (!onDemand)
        {
            dynamic trigger = definition.Triggers.Create(1); // time trigger with indefinite repetition
            trigger.StartBoundary = DateTime.UtcNow.AddMinutes(TaskMinutes).ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", CultureInfo.InvariantCulture);
            trigger.Repetition.Interval = "PT" + TaskMinutes.ToString(CultureInfo.InvariantCulture) + "M";
        }
        dynamic action = definition.Actions.Create(0);
        action.Path = file;
        action.WorkingDirectory = directory;
        action.Arguments = operation;
        // Create-only if absent. A machine task is writable only by SYSTEM and administrators.
        object permissions = machine ?
            (object)("D:P(A;;FA;;;SY)(A;;FA;;;BA)" + (onDemand ? "(A;;FRFX;;;IU)" : "")) : null;
        folder.RegisterTaskDefinition(name, definition, previous == null ? 2 : 4, account, null, logon, permissions);
    }
}
