// Loaded only by run-mixed-dpi.ps1 on a disposable Windows runner. The
// software device lives exactly as long as the handle (or this process).
using System;
using System.Runtime.InteropServices;
using System.Threading;

namespace MoonCI
{
    public static class VirtualDisplay
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct CreateInfo
        {
            public uint size;
            public string instance;
            public IntPtr hardwareIds, compatibleIds, container;
            public uint capabilities;
            public string description;
            public IntPtr location, security;
        }

        delegate void Created(IntPtr device, int result, IntPtr context, IntPtr instanceId);

        [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        static extern int SwDeviceCreate(string enumerator, string parent, ref CreateInfo info,
            uint count, IntPtr properties, Created callback, IntPtr context, out IntPtr device);
        [DllImport("cfgmgr32.dll")]
        static extern void SwDeviceClose(IntPtr device);
        [DllImport("user32.dll")]
        static extern int GetSystemMetrics(int index);
        [DllImport("user32.dll")]
        static extern int SetDisplayConfig(uint count, IntPtr paths, uint modes, IntPtr modeInfo, uint flags);

        // The callback can run before Create returns, or after a timeout.
        // Keep it rooted until the PowerShell process exits.
        static readonly ManualResetEventSlim ready = new ManualResetEventSlim();
        static readonly Created callback = OnCreated;
        static IntPtr handle;
        static int status;
        public static string Instance { get; private set; }
        public static int Count { get { return GetSystemMetrics(80); } } // SM_CMONITORS

        static void OnCreated(IntPtr device, int result, IntPtr context, IntPtr instanceId)
        {
            status = result;
            Instance = Marshal.PtrToStringUni(instanceId);
            ready.Set();
        }

        public static void Connect()
        {
            if (handle != IntPtr.Zero || ready.IsSet || Count != 1)
                throw new InvalidOperationException("Expected one display on a fresh runner.");
            var info = new CreateInfo {
                size = (uint)Marshal.SizeOf(typeof(CreateInfo)),
                instance = "MoonMixedDpi",
                hardwareIds = Marshal.StringToHGlobalUni("MttVDD\0"), // MULTI_SZ
                capabilities = 1 | 2 | 8, // removable, silent install, driver required
                description = "Moon mixed-DPI test display"
            };
            try
            {
                Marshal.ThrowExceptionForHR(SwDeviceCreate("MoonDisplayTest", @"HTREE\ROOT\0",
                    ref info, 0, IntPtr.Zero, callback, IntPtr.Zero, out handle));
            }
            finally { Marshal.FreeHGlobal(info.hardwareIds); }
            if (!ready.Wait(TimeSpan.FromSeconds(30)))
                throw new TimeoutException("Timed out creating the software display device.");
            Marshal.ThrowExceptionForHR(status);

            // PnP can complete before the indirect display driver reports its
            // first monitor. Let Windows extend automatically when possible.
            int result = 0;
            for (int i = 0; i < 30 && Count == 1; ++i)
            {
                Thread.Sleep(1000);
                if (Count == 1 && i % 3 == 2)
                    result = SetDisplayConfig(0, IntPtr.Zero, 0, IntPtr.Zero, 0x80 | 4); // APPLY | TOPOLOGY_EXTEND
            }
            if (Count != 2)
                throw new InvalidOperationException("Expected two extended displays. Count=" + Count +
                    ", SetDisplayConfig=" + result + ".");
        }

        public static void Disconnect()
        {
            if (handle == IntPtr.Zero) return;
            SwDeviceClose(handle);
            handle = IntPtr.Zero;
            if (!SpinWait.SpinUntil(() => Count == 1, TimeSpan.FromSeconds(15)))
                throw new TimeoutException("Windows did not remove the temporary display.");
        }
    }
}
