using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using Microsoft.Win32;

namespace MetrolistIsland
{
    internal static class MetrolistIslandSync
    {
        private const string MUTEX_NAME = "Local\\MetrolistDynamicIslandSync";
        private const string STOP_EVENT_NAME = "Local\\MetrolistDynamicIslandSyncStop";
        private const string ISLAND_V2_STOP_EVENT_NAME = "Local\\MetrolistDynamicIslandV2Stop";
        private const string PAIRING_ACTIVE_EVENT_NAME = "Local\\MetrolistDynamicIslandV2Pairing";
        private const string RUN_REG_PATH = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
        private const string RUN_VALUE_NAME = "MetrolistDynamicIslandSync";
        private const string ISLAND_PROC_NAME = "metrolist-dynamic-island";
        private const string LEGACY_V1_PROC_NAME = "dynamic-island";
        private const uint MOVEFILE_REPLACE_EXISTING = 0x00000001;
        private const uint MOVEFILE_WRITE_THROUGH = 0x00000008;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool MoveFileEx(string lpExistingFileName, string lpNewFileName, uint dwFlags);

        [STAThread]
        public static int Main(string[] args)
        {
            string exePath = System.Reflection.Assembly.GetExecutingAssembly().Location;
            string syncDir = Path.GetDirectoryName(exePath);
            string rootDir = Path.GetFullPath(Path.Combine(syncDir, ".."));
            string islandExe = Path.Combine(rootDir, "island", "metrolist-dynamic-island.exe");
            string stateFile = Path.Combine(rootDir, "island", "island-state.json");

            bool seedOnly = false;
            bool noRegistry = false;
            bool stopRequested = false;

            for (int i = 0; i < args.Length; i++)
            {
                string a = args[i];
                if (a == "--state-file" && i + 1 < args.Length)
                {
                    stateFile = args[++i];
                }
                else if (a == "--seed-only")
                {
                    seedOnly = true;
                }
                else if (a == "--no-registry")
                {
                    noRegistry = true;
                }
                else if (a == "--stop")
                {
                    stopRequested = true;
                }
                else if (a == "--dry-run-state" && i + 3 < args.Length)
                {
                    bool ml = args[i + 1] == "1" || string.Equals(args[i + 1], "true", StringComparison.OrdinalIgnoreCase);
                    bool ag = args[i + 2] == "1" || string.Equals(args[i + 2], "true", StringComparison.OrdinalIgnoreCase);
                    bool isl = args[i + 3] == "1" || string.Equals(args[i + 3], "true", StringComparison.OrdinalIgnoreCase);
                    bool pairing = (i + 4 < args.Length) && (args[i + 4] == "1" || string.Equals(args[i + 4], "true", StringComparison.OrdinalIgnoreCase));
                    string decision = EvaluateDecision(ml, ag, isl, pairing);
                    JavaScriptSerializer ser = new JavaScriptSerializer();
                    Dictionary<string, object> payload = new Dictionary<string, object>();
                    payload["targetExe"] = islandExe;
                    payload["metrolistRunning"] = ml;
                    payload["antigravityRunning"] = ag;
                    payload["islandRunning"] = isl;
                    payload["pairingActive"] = pairing;
                    payload["decision"] = decision;
                    Console.Out.WriteLine(ser.Serialize(payload));
                    Console.Out.Flush();
                    return 0;
                }
            }

            if (stopRequested)
            {
                StopDaemonAndIsland();
                return 0;
            }

            if (seedOnly)
            {
                EnsureStateSeeded(stateFile);
                if (!noRegistry)
                {
                    EnsureWindowsRunKey(exePath);
                }
                return 0;
            }

            bool createdNew;
            using (Mutex mutex = new Mutex(true, MUTEX_NAME, out createdNew))
            {
                if (!createdNew)
                {
                    return 0;
                }

                // Retire any leftover v1 stock dynamic-island.exe so v1 and v2 never collide
                TerminateProcessesByName(LEGACY_V1_PROC_NAME);
                EnsureStateSeeded(stateFile);
                if (!noRegistry)
                {
                    EnsureWindowsRunKey(exePath);
                }

                using (EventWaitHandle stopEvent = new EventWaitHandle(false, EventResetMode.ManualReset, STOP_EVENT_NAME))
                {
                    stopEvent.Reset();
                    RunLifecycleLoop(stopEvent, islandExe, stateFile);
                }
            }

            return 0;
        }

        public static string EvaluateDecision(bool metrolistRunning, bool antigravityRunning, bool islandRunning, bool pairingActive)
        {
            if (pairingActive)
            {
                return islandRunning ? "KEEP" : "IDLE";
            }
            bool hostActive = metrolistRunning || antigravityRunning;
            if (hostActive)
            {
                return islandRunning ? "KEEP" : "LAUNCH";
            }
            return islandRunning ? "STOP" : "IDLE";
        }

        private static bool IsNamedEventSignaled(string eventName)
        {
            try
            {
                using (EventWaitHandle ev = EventWaitHandle.OpenExisting(eventName))
                {
                    return ev.WaitOne(0);
                }
            }
            catch
            {
                return false;
            }
        }

        private static void RunLifecycleLoop(EventWaitHandle stopEvent, string islandExe, string stateFile)
        {
            bool wasHostActive = false;
            bool wasMetrolistRunning = false;
            bool wasAntigravityRunning = false;
            bool userDismissedThisSession = false;
            bool weSawIslandAliveThisSession = false;
            DateTime lastLaunchUtc = DateTime.MinValue;
            DateTime hostMissingSinceUtc = DateTime.MinValue;

            while (true)
            {
                try
                {
                    bool metrolistRunning = IsProcessRunning("Metrolist");
                    bool antigravityRunning = IsProcessRunning("Antigravity");
                    bool pairingActive = IsNamedEventSignaled(PAIRING_ACTIVE_EVENT_NAME);
                    bool hostActive = metrolistRunning || antigravityRunning || pairingActive;
                    bool islandRunning = IsProcessRunning(ISLAND_PROC_NAME);

                    if (hostActive)
                    {
                        hostMissingSinceUtc = DateTime.MinValue;
                        bool newlyOpenedHost = (!wasMetrolistRunning && metrolistRunning) || (!wasAntigravityRunning && antigravityRunning);

                        if (!wasHostActive || newlyOpenedHost)
                        {
                            wasHostActive = true;
                            userDismissedThisSession = false;
                            weSawIslandAliveThisSession = islandRunning;
                            if (!islandRunning)
                            {
                                lastLaunchUtc = DateTime.MinValue;
                            }
                        }

                        if (islandRunning)
                        {
                            if (lastLaunchUtc == DateTime.MinValue || (DateTime.UtcNow - lastLaunchUtc).TotalMilliseconds >= 3000)
                            {
                                weSawIslandAliveThisSession = true;
                            }
                        }
                        else if (weSawIslandAliveThisSession)
                        {
                            userDismissedThisSession = true;
                        }

                        bool inStartupGrace = lastLaunchUtc != DateTime.MinValue && (DateTime.UtcNow - lastLaunchUtc).TotalMilliseconds < 3000;
                        if (EvaluateDecision(metrolistRunning, antigravityRunning, islandRunning, pairingActive) == "LAUNCH"
                            && !userDismissedThisSession
                            && !inStartupGrace
                            && File.Exists(islandExe))
                        {
                            ResetNamedEventIfPresent(ISLAND_V2_STOP_EVENT_NAME);
                            EnsureStateSeeded(stateFile);
                            ProcessStartInfo psi = new ProcessStartInfo(islandExe);
                            psi.UseShellExecute = false;
                            psi.WorkingDirectory = Path.GetDirectoryName(islandExe);
                            using (Process started = Process.Start(psi)) { }
                            lastLaunchUtc = DateTime.UtcNow;
                        }
                    }
                    else
                    {
                        if (wasHostActive || islandRunning)
                        {
                            if (hostMissingSinceUtc == DateTime.MinValue)
                            {
                                hostMissingSinceUtc = DateTime.UtcNow;
                            }
                            else if ((DateTime.UtcNow - hostMissingSinceUtc).TotalMilliseconds >= 2500)
                            {
                                TerminateDynamicIsland();
                                wasHostActive = false;
                                userDismissedThisSession = false;
                                weSawIslandAliveThisSession = false;
                                lastLaunchUtc = DateTime.MinValue;
                                hostMissingSinceUtc = DateTime.MinValue;
                            }
                        }
                    }

                    wasMetrolistRunning = metrolistRunning;
                    wasAntigravityRunning = antigravityRunning;
                }
                catch
                {
                }

                if (stopEvent.WaitOne(1400))
                {
                    TerminateDynamicIsland();
                    break;
                }
            }
        }

        private static bool IsProcessRunning(string processName)
        {
            Process[] list = Process.GetProcessesByName(processName);
            bool any = list != null && list.Length > 0;
            if (list != null)
            {
                foreach (Process p in list)
                {
                    try { p.Dispose(); } catch { }
                }
            }
            return any;
        }

        private static void StopDaemonAndIsland()
        {
            try
            {
                using (EventWaitHandle existing = EventWaitHandle.OpenExisting(STOP_EVENT_NAME))
                {
                    existing.Set();
                }
            }
            catch { }

            int selfPid = Process.GetCurrentProcess().Id;
            foreach (Process p in Process.GetProcessesByName("metrolist-island-sync"))
            {
                try
                {
                    if (p.Id != selfPid)
                    {
                        if (!p.WaitForExit(2000))
                        {
                            p.Kill();
                        }
                    }
                }
                catch { }
                finally
                {
                    try { p.Dispose(); } catch { }
                }
            }

            TerminateDynamicIsland();
        }

        private static void ResetNamedEventIfPresent(string eventName)
        {
            try
            {
                using (EventWaitHandle ev = EventWaitHandle.OpenExisting(eventName))
                {
                    ev.Reset();
                }
            }
            catch { }
        }

        private static void SignalNamedEventIfPresent(string eventName)
        {
            try
            {
                using (EventWaitHandle ev = EventWaitHandle.OpenExisting(eventName))
                {
                    ev.Set();
                }
            }
            catch { }
        }

        private static void TerminateDynamicIsland()
        {
            SignalNamedEventIfPresent(ISLAND_V2_STOP_EVENT_NAME);
            TerminateProcessesByName(ISLAND_PROC_NAME);
            TerminateProcessesByName(LEGACY_V1_PROC_NAME);
        }

        private static void TerminateProcessesByName(string procName)
        {
            Process[] procs = Process.GetProcessesByName(procName);
            if (procs == null || procs.Length == 0) return;

            foreach (Process p in procs)
            {
                try
                {
                    if (!p.HasExited)
                    {
                        p.CloseMainWindow();
                    }
                }
                catch { }
            }

            Thread.Sleep(500);

            foreach (Process p in procs)
            {
                try
                {
                    if (!p.HasExited)
                    {
                        p.Kill();
                        p.WaitForExit(1200);
                    }
                }
                catch { }
                finally
                {
                    try { p.Dispose(); } catch { }
                }
            }
        }

        private static void EnsureWindowsRunKey(string exePath)
        {
            try
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(RUN_REG_PATH, true))
                {
                    if (key == null) return;
                    if (key.GetValue("Dynamic Island") != null) key.DeleteValue("Dynamic Island", false);
                    if (key.GetValue("com.heyyczer.dynamicisland") != null) key.DeleteValue("com.heyyczer.dynamicisland", false);

                    string quoted = "\"" + exePath + "\"";
                    key.SetValue(RUN_VALUE_NAME, quoted, RegistryValueKind.String);
                }
            }
            catch { }
        }

        private static void EnsureStateSeeded(string stateFile)
        {
            JavaScriptSerializer ser = new JavaScriptSerializer();
            ser.MaxJsonLength = 2 * 1024 * 1024;

            Dictionary<string, object> state;
            if (!TryReadJsonMap(ser, stateFile, out state))
            {
                // Corrupt or mid-write JSON: never wipe existing state/token
                return;
            }

            bool dirty = !File.Exists(stateFile);
            if (!state.ContainsKey("edge") || state["edge"] == null)
            {
                state["edge"] = "top";
                dirty = true;
            }
            if (!state.ContainsKey("style") || state["style"] == null)
            {
                state["style"] = "pill";
                dirty = true;
            }

            if (dirty)
            {
                WriteAtomicJson(ser, stateFile, state);
            }
        }

        private static bool TryReadJsonMap(JavaScriptSerializer ser, string path, out Dictionary<string, object> result)
        {
            if (!File.Exists(path))
            {
                result = new Dictionary<string, object>();
                return true;
            }
            try
            {
                string raw = File.ReadAllText(path, Encoding.UTF8);
                if (string.IsNullOrWhiteSpace(raw))
                {
                    result = new Dictionary<string, object>();
                    return true;
                }
                Dictionary<string, object> parsed = ser.Deserialize<Dictionary<string, object>>(raw);
                if (parsed == null)
                {
                    result = null;
                    return false;
                }
                result = parsed;
                return true;
            }
            catch
            {
                result = null;
                return false;
            }
        }

        private static void WriteAtomicJson(JavaScriptSerializer ser, string path, object data)
        {
            string dir = Path.GetDirectoryName(path);
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            string json = ser.Serialize(data);
            string tmp = Path.Combine(dir ?? ".", "." + Path.GetFileName(path) + "." + Guid.NewGuid().ToString("N") + ".tmp");
            File.WriteAllText(tmp, json, new UTF8Encoding(false));
            if (!MoveFileEx(tmp, path, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH))
            {
                File.Copy(tmp, path, true);
                try { File.Delete(tmp); } catch { }
            }
        }
    }
}
