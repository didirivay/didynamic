using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Runtime.InteropServices;
using System.Text;
using System.Web.Script.Serialization;

namespace MetrolistIsland
{
    internal static class MetrolistCtl
    {
        private const int TOTAL_DEADLINE_MS = 3600;
        private const int SW_RESTORE = 9;
        private const int SW_SHOW = 5;
        private const int GWL_EXSTYLE = -20;
        private const uint WS_EX_TOOLWINDOW = 0x00000080;
        private const uint GW_OWNER = 4;
        private const uint MOVEFILE_REPLACE_EXISTING = 0x00000001;
        private const uint MOVEFILE_WRITE_THROUGH = 0x00000008;

        private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

        [DllImport("user32.dll")]
        private static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern bool IsIconic(IntPtr hWnd);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

        [DllImport("user32.dll")]
        private static extern IntPtr GetWindow(IntPtr hWnd, uint uCmd);

        [DllImport("user32.dll")]
        private static extern int GetWindowLong(IntPtr hWnd, int nIndex);

        [DllImport("user32.dll")]
        private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

        [DllImport("user32.dll")]
        private static extern bool BringWindowToTop(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern void SwitchToThisWindow(IntPtr hWnd, bool fAltTab);

        [DllImport("user32.dll")]
        private static extern IntPtr GetForegroundWindow();

        [DllImport("kernel32.dll")]
        private static extern uint GetCurrentThreadId();

        [DllImport("user32.dll")]
        private static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool MoveFileEx(string lpExistingFileName, string lpNewFileName, uint dwFlags);

        [STAThread]
        public static int Main(string[] args)
        {
            Stopwatch deadlineClock = Stopwatch.StartNew();
            string exeDir = AppDomain.CurrentDomain.BaseDirectory;
            string configPath = Path.Combine(exeDir, "config.json");
            string stateDir = Path.Combine(exeDir, "state");
            bool dryRun = false;

            List<string> positional = new List<string>();
            bool pastFlags = false;
            for (int i = 0; i < args.Length; i++)
            {
                string a = args[i];
                if (!pastFlags && a == "--config" && i + 1 < args.Length)
                {
                    configPath = args[++i];
                }
                else if (!pastFlags && a == "--state-dir" && i + 1 < args.Length)
                {
                    stateDir = args[++i];
                }
                else if (!pastFlags && a == "--dry-run")
                {
                    dryRun = true;
                }
                else
                {
                    pastFlags = true;
                    positional.Add(a);
                }
            }

            Directory.CreateDirectory(stateDir);
            string verb = positional.Count > 0 ? positional[0] : "status";
            string reqId = positional.Count > 1 ? positional[1] : Guid.NewGuid().ToString("N");

            try
            {
                if (verb == "focus")
                {
                    HandleFocus(stateDir, reqId, dryRun, exeDir);
                }
                else if (verb == "configure")
                {
                    int port = 8765;
                    if (positional.Count > 2)
                    {
                        int parsed;
                        if (int.TryParse(positional[2], out parsed) && parsed >= 1 && parsed <= 65535)
                        {
                            port = parsed;
                        }
                    }
                    string token = positional.Count > 3 ? positional[3].Trim() : "";
                    HandleConfigure(configPath, stateDir, reqId, port, token, deadlineClock);
                }
                else if (verb == "status")
                {
                    HandleStatus(configPath, stateDir, reqId, deadlineClock);
                }
                else if (verb == "operations")
                {
                    HandleOperations(configPath, stateDir, reqId, deadlineClock);
                }
                else if (verb == "search")
                {
                    string query = positional.Count > 2 ? positional[2] : "";
                    HandleSearch(configPath, stateDir, reqId, query, deadlineClock);
                }
                else if (verb == "playlists")
                {
                    HandlePlaylists(configPath, stateDir, reqId, deadlineClock);
                }
                else if (verb == "playlist-songs")
                {
                    string plId = positional.Count > 2 ? positional[2] : "";
                    HandlePlaylistSongs(configPath, stateDir, reqId, plId, deadlineClock);
                }
                else if (verb == "play-songs")
                {
                    string csv = positional.Count > 2 ? positional[2] : "";
                    bool shuffle = positional.Count > 3 && string.Equals(positional[3], "true", StringComparison.OrdinalIgnoreCase);
                    HandlePlaySongs(configPath, stateDir, reqId, csv, shuffle, deadlineClock);
                }
                else if (verb == "play-playlist")
                {
                    string plId = positional.Count > 2 ? positional[2] : "";
                    bool shuffle = positional.Count > 3 && string.Equals(positional[3], "true", StringComparison.OrdinalIgnoreCase);
                    HandlePlayPlaylist(configPath, stateDir, reqId, plId, shuffle, deadlineClock);
                }
                else if (verb == "control")
                {
                    string op = positional.Count > 2 ? positional[2] : "toggle";
                    HandleControl(configPath, stateDir, reqId, op, deadlineClock);
                }
                else
                {
                    Dictionary<string, object> err = BaseResponse(reqId, false);
                    err["error"] = "Unknown command: " + verb;
                    WriteAtomicJson(Path.Combine(stateDir, "last_action.json"), err);
                    return 1;
                }
            }
            catch (Exception ex)
            {
                Dictionary<string, object> err = BaseResponse(reqId, false);
                if (verb == "status" || verb == "configure")
                {
                    int existingPort;
                    string existingTok;
                    err["configured"] = TryLoadConfig(configPath, out existingPort, out existingTok);
                    err["connected"] = false;
                }
                err["error"] = ex.Message;
                string targetFile = TargetStateFileForVerb(verb);
                WriteAtomicJson(Path.Combine(stateDir, targetFile), err);
                return 1;
            }

            return 0;
        }

        private static int RemainingBudgetMs(Stopwatch clock)
        {
            int left = TOTAL_DEADLINE_MS - (int)clock.ElapsedMilliseconds;
            return left < 250 ? 250 : left;
        }

        private static bool HasRetryBudget(Stopwatch clock)
        {
            return (TOTAL_DEADLINE_MS - (int)clock.ElapsedMilliseconds) >= 600;
        }

        private static string TargetStateFileForVerb(string verb)
        {
            if (verb == "status" || verb == "configure") return "status.json";
            if (verb == "search") return "search.json";
            if (verb == "playlists" || verb == "playlist-songs") return "playlists.json";
            if (verb == "operations") return "operations.json";
            return "last_action.json";
        }

        private static Dictionary<string, object> BaseResponse(string reqId, bool ok)
        {
            Dictionary<string, object> d = new Dictionary<string, object>();
            d["requestId"] = reqId;
            d["ok"] = ok;
            d["timestampMs"] = (long)(DateTime.UtcNow - new DateTime(1970, 1, 1, 0, 0, 0, DateTimeKind.Utc)).TotalMilliseconds;
            return d;
        }

        private static void HandleFocus(string stateDir, string reqId, bool dryRun, string exeDir)
        {
            Process[] procs = Process.GetProcessesByName("Metrolist");
            HashSet<uint> pids = new HashSet<uint>();
            foreach (Process p in procs)
            {
                try { pids.Add((uint)p.Id); }
                catch { }
                finally { try { p.Dispose(); } catch { } }
            }

            IntPtr bestVisibleHwnd = IntPtr.Zero;
            int bestScore = -1;

            if (pids.Count > 0)
            {
                EnumWindows(delegate(IntPtr hWnd, IntPtr lParam)
                {
                    uint pid;
                    GetWindowThreadProcessId(hWnd, out pid);
                    if (!pids.Contains(pid)) return true;

                    if (GetWindow(hWnd, GW_OWNER) != IntPtr.Zero) return true;
                    uint exStyle = (uint)GetWindowLong(hWnd, GWL_EXSTYLE);
                    if ((exStyle & WS_EX_TOOLWINDOW) != 0) return true;

                    bool visible = IsWindowVisible(hWnd) || IsIconic(hWnd);
                    if (!visible) return true;

                    StringBuilder sb = new StringBuilder(512);
                    int len = GetWindowText(hWnd, sb, sb.Capacity);
                    string title = len > 0 ? sb.ToString() : "";

                    // Weight visible/iconic main window strictly above Miniplayer tie-breaker
                    int score = 10;
                    if (len > 0) score += 4;
                    if (!string.Equals(title.Trim(), "Miniplayer", StringComparison.OrdinalIgnoreCase)) score += 2;

                    if (score > bestScore)
                    {
                        bestScore = score;
                        bestVisibleHwnd = hWnd;
                    }
                    return true;
                }, IntPtr.Zero);
            }

            bool focused = false;
            bool launchedFallback = false;

            if (!dryRun)
            {
                if (bestVisibleHwnd != IntPtr.Zero)
                {
                    ForceActivateWindow(bestVisibleHwnd);
                    focused = true;
                }
                else
                {
                    string metrolistExe = ResolveMetrolistExe(exeDir);
                    if (File.Exists(metrolistExe))
                    {
                        ProcessStartInfo psi = new ProcessStartInfo(metrolistExe);
                        psi.UseShellExecute = true;
                        psi.WorkingDirectory = Path.GetDirectoryName(metrolistExe);
                        using (Process started = Process.Start(psi)) { }
                        launchedFallback = true;
                        focused = true;
                    }
                }
            }

            Dictionary<string, object> res = BaseResponse(reqId, true);
            res["action"] = "focus";
            res["processRunning"] = pids.Count > 0;
            res["foundWindow"] = bestVisibleHwnd != IntPtr.Zero;
            res["focused"] = focused;
            res["launchedFallback"] = launchedFallback;
            WriteAtomicJson(Path.Combine(stateDir, "last_action.json"), res);
        }

        private static string ResolveMetrolistExe(string exeDir)
        {
            string candidate1 = Path.GetFullPath(Path.Combine(exeDir, "..", "app", "Metrolist.exe"));
            if (File.Exists(candidate1)) return candidate1;
            string localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            return Path.Combine(localAppData, "Programs", "Metrolist", "app", "Metrolist.exe");
        }

        private static void ForceActivateWindow(IntPtr hwnd)
        {
            if (IsIconic(hwnd))
            {
                ShowWindow(hwnd, SW_RESTORE);
            }
            else if (!IsWindowVisible(hwnd))
            {
                ShowWindow(hwnd, SW_SHOW);
            }

            uint currentThread = GetCurrentThreadId();
            IntPtr fg = GetForegroundWindow();
            uint fgPid;
            uint fgThread = fg != IntPtr.Zero ? GetWindowThreadProcessId(fg, out fgPid) : 0;
            bool attached = false;
            try
            {
                if (fgThread != 0 && fgThread != currentThread)
                {
                    attached = AttachThreadInput(currentThread, fgThread, true);
                }
                BringWindowToTop(hwnd);
                if (!SetForegroundWindow(hwnd))
                {
                    SwitchToThisWindow(hwnd, true);
                }
            }
            finally
            {
                if (attached)
                {
                    AttachThreadInput(currentThread, fgThread, false);
                }
            }
        }

        private static void HandleConfigure(string configPath, string stateDir, string reqId, int port, string token, Stopwatch clock)
        {
            int prevPort;
            string prevTok;
            bool hadExistingConfig = TryLoadConfig(configPath, out prevPort, out prevTok);

            if (string.IsNullOrEmpty(token))
            {
                Dictionary<string, object> emptyRes = BaseResponse(reqId, false);
                emptyRes["configured"] = hadExistingConfig;
                emptyRes["connected"] = false;
                emptyRes["port"] = port;
                emptyRes["error"] = "Token tidak boleh kosong.";
                WriteAtomicJson(Path.Combine(stateDir, "status.json"), emptyRes);
                return;
            }

            // Probe authenticated now_playing FIRST within budget
            ApiResult npRes = CallApi(port, token, "POST", "/api/v1/now_playing", new Dictionary<string, object>(), RemainingBudgetMs(clock));
            bool connected = npRes.Ok;
            object opsData = null;

            if (connected)
            {
                Dictionary<string, object> cfg = new Dictionary<string, object>();
                cfg["port"] = port;
                cfg["token"] = token;

                if (HasRetryBudget(clock))
                {
                    ApiResult opsRes = CallApi(port, token, "GET", "/api/v1/operations", null, RemainingBudgetMs(clock));
                    if (opsRes.Ok && opsRes.Data != null)
                    {
                        opsData = opsRes.Data;
                        cfg["operations"] = opsData;
                    }
                }

                string cfgDir = Path.GetDirectoryName(configPath);
                if (!string.IsNullOrEmpty(cfgDir)) Directory.CreateDirectory(cfgDir);
                WriteAtomicJson(configPath, cfg);
            }

            Dictionary<string, object> res = BaseResponse(reqId, connected);
            res["configured"] = connected || hadExistingConfig;
            res["connected"] = connected;
            res["port"] = port;
            if (opsData != null) res["operations"] = opsData;
            if (npRes.Data != null) res["nowPlaying"] = npRes.Data;
            if (!connected)
            {
                res["error"] = npRes.Error;
            }
            WriteAtomicJson(Path.Combine(stateDir, "status.json"), res);
        }

        private static bool TryLoadConfig(string configPath, out int port, out string token)
        {
            port = 8765;
            token = "";
            if (!File.Exists(configPath)) return false;

            try
            {
                JavaScriptSerializer ser = CreateSerializer();
                Dictionary<string, object> cfg = ser.Deserialize<Dictionary<string, object>>(File.ReadAllText(configPath, Encoding.UTF8));
                if (cfg == null) return false;
                if (cfg.ContainsKey("port") && cfg["port"] != null)
                {
                    int p;
                    if (int.TryParse(cfg["port"].ToString(), out p) && p >= 1 && p <= 65535) port = p;
                }
                if (cfg.ContainsKey("token") && cfg["token"] != null)
                {
                    token = cfg["token"].ToString().Trim();
                }
                return !string.IsNullOrEmpty(token);
            }
            catch
            {
                return false;
            }
        }

        private static void HandleStatus(string configPath, string stateDir, string reqId, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                Dictionary<string, object> unconf = BaseResponse(reqId, false);
                unconf["configured"] = false;
                unconf["connected"] = false;
                unconf["port"] = port;
                unconf["error"] = "Remote API Metrolist belum dihubungkan.";
                WriteAtomicJson(Path.Combine(stateDir, "status.json"), unconf);
                return;
            }

            ApiResult np = CallApi(port, token, "POST", "/api/v1/now_playing", new Dictionary<string, object>(), RemainingBudgetMs(clock));
            Dictionary<string, object> res = BaseResponse(reqId, np.Ok);
            res["configured"] = true;
            res["connected"] = np.Ok;
            res["port"] = port;
            if (np.Data != null) res["nowPlaying"] = np.Data;
            if (!np.Ok) res["error"] = np.Error;
            WriteAtomicJson(Path.Combine(stateDir, "status.json"), res);
        }

        private static void HandleOperations(string configPath, string stateDir, string reqId, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                WriteUnconfigured(stateDir, "operations.json", reqId);
                return;
            }
            ApiResult api = CallApi(port, token, "GET", "/api/v1/operations", null, RemainingBudgetMs(clock));
            Dictionary<string, object> res = BaseResponse(reqId, api.Ok);
            res["statusCode"] = api.StatusCode;
            if (api.Data != null) res["data"] = api.Data;
            if (!api.Ok) res["error"] = api.Error;
            WriteAtomicJson(Path.Combine(stateDir, "operations.json"), res);
        }

        private static void HandleSearch(string configPath, string stateDir, string reqId, string query, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                WriteUnconfigured(stateDir, "search.json", reqId);
                return;
            }
            Dictionary<string, object> body = new Dictionary<string, object>();
            body["query"] = query;
            ApiResult api = CallApi(port, token, "POST", "/api/v1/search_songs", body, RemainingBudgetMs(clock));
            Dictionary<string, object> res = BaseResponse(reqId, api.Ok);
            res["statusCode"] = api.StatusCode;
            res["query"] = query;
            if (api.Data != null) res["data"] = api.Data;
            if (!api.Ok) res["error"] = api.Error;
            WriteAtomicJson(Path.Combine(stateDir, "search.json"), res);
        }

        private static void HandlePlaylists(string configPath, string stateDir, string reqId, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                WriteUnconfigured(stateDir, "playlists.json", reqId);
                return;
            }
            ApiResult api = CallApi(port, token, "POST", "/api/v1/list_playlists", new Dictionary<string, object>(), RemainingBudgetMs(clock));
            Dictionary<string, object> res = BaseResponse(reqId, api.Ok);
            res["statusCode"] = api.StatusCode;
            res["mode"] = "list";
            if (api.Data != null) res["data"] = api.Data;
            if (!api.Ok) res["error"] = api.Error;
            WriteAtomicJson(Path.Combine(stateDir, "playlists.json"), res);
        }

        private static void HandlePlaylistSongs(string configPath, string stateDir, string reqId, string playlistId, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                WriteUnconfigured(stateDir, "playlists.json", reqId);
                return;
            }
            Dictionary<string, object> body = new Dictionary<string, object>();
            body["playlist_id"] = playlistId;
            ApiResult api = CallApi(port, token, "POST", "/api/v1/get_playlist", body, RemainingBudgetMs(clock));
            if (!api.Ok && api.StatusCode == 400 && HasRetryBudget(clock))
            {
                Dictionary<string, object> alt = new Dictionary<string, object>();
                alt["id"] = playlistId;
                ApiResult retry = CallApi(port, token, "POST", "/api/v1/get_playlist", alt, RemainingBudgetMs(clock));
                if (retry.Ok) api = retry;
            }
            Dictionary<string, object> res = BaseResponse(reqId, api.Ok);
            res["statusCode"] = api.StatusCode;
            res["mode"] = "detail";
            res["playlistId"] = playlistId;
            if (api.Data != null) res["data"] = api.Data;
            if (!api.Ok) res["error"] = api.Error;
            WriteAtomicJson(Path.Combine(stateDir, "playlists.json"), res);
        }

        private static void HandlePlaySongs(string configPath, string stateDir, string reqId, string csvVideoIds, bool shuffle, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                WriteUnconfigured(stateDir, "last_action.json", reqId);
                return;
            }
            string[] rawParts = csvVideoIds.Split(new char[] { ',' }, StringSplitOptions.RemoveEmptyEntries);
            List<string> ids = new List<string>();
            foreach (string p in rawParts)
            {
                string trimmed = p.Trim();
                if (trimmed.Length > 0) ids.Add(trimmed);
            }

            Dictionary<string, object> body = new Dictionary<string, object>();
            body["video_ids"] = ids;
            body["shuffle"] = shuffle;
            ApiResult api = CallApi(port, token, "POST", "/api/v1/play", body, RemainingBudgetMs(clock));
            Dictionary<string, object> res = BaseResponse(reqId, api.Ok);
            res["statusCode"] = api.StatusCode;
            res["action"] = "play-songs";
            if (api.Data != null) res["data"] = api.Data;
            if (!api.Ok) res["error"] = api.Error;
            WriteAtomicJson(Path.Combine(stateDir, "last_action.json"), res);
        }

        private static void HandlePlayPlaylist(string configPath, string stateDir, string reqId, string playlistId, bool shuffle, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                WriteUnconfigured(stateDir, "last_action.json", reqId);
                return;
            }
            Dictionary<string, object> body = new Dictionary<string, object>();
            body["playlist_id"] = playlistId;
            body["shuffle"] = shuffle;
            ApiResult api = CallApi(port, token, "POST", "/api/v1/play", body, RemainingBudgetMs(clock));
            Dictionary<string, object> res = BaseResponse(reqId, api.Ok);
            res["statusCode"] = api.StatusCode;
            res["action"] = "play-playlist";
            if (api.Data != null) res["data"] = api.Data;
            if (!api.Ok) res["error"] = api.Error;
            WriteAtomicJson(Path.Combine(stateDir, "last_action.json"), res);
        }

        private static void HandleControl(string configPath, string stateDir, string reqId, string op, Stopwatch clock)
        {
            int port;
            string token;
            if (!TryLoadConfig(configPath, out port, out token))
            {
                WriteUnconfigured(stateDir, "last_action.json", reqId);
                return;
            }
            Dictionary<string, object> body = new Dictionary<string, object>();
            body["action"] = op;
            ApiResult api = CallApi(port, token, "POST", "/api/v1/playback_control", body, RemainingBudgetMs(clock));
            if (!api.Ok && api.StatusCode == 400 && HasRetryBudget(clock))
            {
                Dictionary<string, object> alt = new Dictionary<string, object>();
                alt["command"] = op;
                ApiResult retry = CallApi(port, token, "POST", "/api/v1/playback_control", alt, RemainingBudgetMs(clock));
                if (retry.Ok) api = retry;
            }
            Dictionary<string, object> res = BaseResponse(reqId, api.Ok);
            res["statusCode"] = api.StatusCode;
            res["action"] = "control";
            res["operation"] = op;
            if (api.Data != null) res["data"] = api.Data;
            if (!api.Ok) res["error"] = api.Error;
            WriteAtomicJson(Path.Combine(stateDir, "last_action.json"), res);
        }

        private static void WriteUnconfigured(string stateDir, string fileName, string reqId)
        {
            Dictionary<string, object> res = BaseResponse(reqId, false);
            res["configured"] = false;
            res["connected"] = false;
            res["error"] = "Remote API Metrolist belum dihubungkan.";
            WriteAtomicJson(Path.Combine(stateDir, fileName), res);
        }

        private struct ApiResult
        {
            public bool Ok;
            public int StatusCode;
            public object Data;
            public string Error;
        }

        private static ApiResult CallApi(int port, string token, string method, string route, Dictionary<string, object> payload, int budgetMs)
        {
            ApiResult result = new ApiResult();
            string url = string.Format("http://127.0.0.1:{0}{1}", port, route);
            JavaScriptSerializer ser = CreateSerializer();
            int perOpTimeout = budgetMs < 350 ? 350 : budgetMs;

            try
            {
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create(url);
                req.Method = method;
                req.Timeout = perOpTimeout;
                req.ReadWriteTimeout = perOpTimeout;
                req.AllowAutoRedirect = false;
                req.Proxy = null;
                req.KeepAlive = false;
                req.Accept = "application/json";
                req.Headers["Authorization"] = "Bearer " + token;

                if (method == "POST")
                {
                    string jsonBody = ser.Serialize(payload ?? new Dictionary<string, object>());
                    byte[] bytes = Encoding.UTF8.GetBytes(jsonBody);
                    req.ContentType = "application/json; charset=utf-8";
                    req.ContentLength = bytes.Length;
                    using (Stream reqStream = req.GetRequestStream())
                    {
                        reqStream.Write(bytes, 0, bytes.Length);
                    }
                }

                using (HttpWebResponse resp = (HttpWebResponse)req.GetResponse())
                {
                    result.StatusCode = (int)resp.StatusCode;
                    string text = ReadStreamText(resp.GetResponseStream());
                    result.Ok = result.StatusCode >= 200 && result.StatusCode < 300;
                    if (!string.IsNullOrEmpty(text))
                    {
                        try { result.Data = ser.DeserializeObject(text); }
                        catch { result.Data = text; }
                    }
                }
            }
            catch (WebException wex)
            {
                using (HttpWebResponse errResp = wex.Response as HttpWebResponse)
                {
                    if (errResp != null)
                    {
                        result.StatusCode = (int)errResp.StatusCode;
                        string errText = ReadStreamText(errResp.GetResponseStream());
                        string apiMsg = ExtractErrorMessage(ser, errText);
                        result.Error = string.Format("HTTP {0}: {1}", result.StatusCode, !string.IsNullOrEmpty(apiMsg) ? apiMsg : errResp.StatusDescription);
                    }
                    else
                    {
                        result.StatusCode = 0;
                        result.Error = "Tidak dapat terhubung ke Metrolist Remote API (127.0.0.1:" + port + "). Pastikan Remote API aktif di Settings Metrolist.";
                    }
                }
                result.Ok = false;
            }
            catch (Exception ex)
            {
                result.Ok = false;
                result.Error = ex.Message;
            }

            return result;
        }

        private static string ExtractErrorMessage(JavaScriptSerializer ser, string text)
        {
            if (string.IsNullOrEmpty(text)) return "";
            try
            {
                Dictionary<string, object> obj = ser.Deserialize<Dictionary<string, object>>(text);
                if (obj != null && obj.ContainsKey("error") && obj["error"] != null)
                {
                    return obj["error"].ToString();
                }
            }
            catch { }
            return text;
        }

        private static string ReadStreamText(Stream stream)
        {
            if (stream == null) return "";
            using (StreamReader sr = new StreamReader(stream, Encoding.UTF8))
            {
                return sr.ReadToEnd();
            }
        }

        private static JavaScriptSerializer CreateSerializer()
        {
            JavaScriptSerializer ser = new JavaScriptSerializer();
            ser.MaxJsonLength = 5 * 1024 * 1024;
            return ser;
        }

        private static void WriteAtomicJson(string path, object data)
        {
            string dir = Path.GetDirectoryName(path);
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            JavaScriptSerializer ser = CreateSerializer();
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
