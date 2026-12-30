use super::*;
use crate::{bar_reload::{self, RegularIdentity}, bspwm, native::BarState};
use std::{env, fs, io::Read, os::unix::fs::{FileTypeExt, MetadataExt}, process::{Command, Stdio}};

const PID: &str = "_NET_WM_PID";
const WM_CHECK: &str = "_NET_SUPPORTING_WM_CHECK";
const WM_NAME: &str = "_NET_WM_NAME";
const CLASS: &str = "WM_CLASS";
const KIND: &str = "_NET_WM_WINDOW_TYPE";
const STRUT: &str = "_NET_WM_STRUT";
const PARTIAL: &str = "_NET_WM_STRUT_PARTIAL";

pub(super) struct Desktop<'a, 'b> { pub(super) state: &'a BarState<'b> }

// Each local subprocess is bounded. Neither diagnostic text nor window titles
// are passed into a subsequent command or delivered back to the user.
fn command(tool: &str, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new("timeout")
        .args(["--kill-after=1s", "2s", tool]).args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("cannot run {tool}: {e}"))?;
    let mut bytes = Vec::new();
    let read = child.stdout.take().expect("requested piped stdout").take(131_073).read_to_end(&mut bytes);
    let status = child.wait().map_err(|e| format!("cannot wait for {tool}: {e}"))?;
    read.map_err(|e| format!("cannot read {tool}: {e}"))?;
    if !status.success() || bytes.len() > 131_072 {
        return Err(format!("{tool} did not return bounded, successful desktop evidence ({status})"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn hex(id: u32) -> String { format!("0x{id:x}") }
fn xid(text: &str) -> Option<u32> { u32::from_str_radix(text.strip_prefix("0x")?, 16).ok().filter(|n| *n > 0) }

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut found = text.lines().filter_map(|line| line.trim_start().strip_prefix(key).map(str::trim));
    let value = found.next()?;
    found.next().is_none().then_some(value)
}

fn leading_xid(value: &str) -> Option<u32> { xid(value.split_ascii_whitespace().next()?) }
fn window_id(text: &str) -> Option<u32> { leading_xid(field(text, "xwininfo: Window id:")?) }

fn children(text: &str) -> Option<Vec<u32>> {
    let mut lines = text.lines();
    // xwininfo prints one blank separator after the last tree row.
    if lines.clone().next_back() == Some("") {
        lines.next_back();
    }
    let count = |line: &str| {
        let line = line.trim();
        line.strip_suffix(" children:").or_else(|| line.strip_suffix(" child:"))
            .or_else(|| (line == "0 children.").then_some("0"))?.parse::<usize>().ok()
    };
    let mut headers = lines.clone().enumerate().filter_map(|(line, value)| count(value).map(|n| (line, n)));
    let (line, count) = headers.next()?;
    if headers.next().is_some() { return None; }
    if count > 512 { return None; }
    // xwininfo can print literal newlines inside a title. Require the complete
    // reported number of rows, not the first N apparent IDs from that output.
    let children: Option<Vec<_>> = lines.skip(line + 1)
        .map(|line| leading_xid(line.strip_prefix("     ")?)).collect();
    let mut children = children?;
    children.sort_unstable();
    if children.len() != count || children.windows(2).any(|pair| pair[0] == pair[1]) { return None; }
    Some(children)
}

fn mapped(text: &str) -> Option<bool> {
    match field(text, "Map State:")? {
        "IsViewable" => Some(true),
        "IsUnMapped" => Some(false),
        _ => None,
    }
}

fn property<'a>(text: &'a str, key: &str, ty: &str) -> Result<Option<&'a str>, String> {
    let mut found = text.lines().filter_map(|line| line.strip_prefix(key))
        .filter(|suffix| suffix.starts_with(['(', ':']));
    let value = found.next().ok_or_else(|| format!("missing {key} property evidence"))?;
    if found.next().is_some() { return Err(format!("duplicate {key} property evidence")); }
    if let Some(missing) = value.strip_prefix(':') {
        if matches!(missing.trim(), "not found." | "no such atom on any window.") { return Ok(None); }
    }
    let typed = value.strip_prefix('(').and_then(|s| s.strip_prefix(ty))
        .and_then(|s| s.strip_prefix(')')).ok_or_else(|| format!("invalid {key} property type"))?;
    let value = if ty == "WINDOW" {
        typed.strip_prefix(": window id # ").or_else(|| typed.trim_start().strip_prefix("= "))
    } else {
        typed.trim_start().strip_prefix("= ")
    };
    value.map(str::trim).map(Some).ok_or_else(|| format!("invalid {key} property evidence"))
}

fn cardinals<const N: usize>(value: &str) -> Option<[u32; N]> {
    value.split(',').map(|part| part.trim().parse().ok()).collect::<Option<Vec<_>>>()?.try_into().ok()
}

fn struts(text: &str, screen: &Screen) -> Result<[u32; 4], String> {
    let invalid = "unsupported window strut";
    let plain = property(text, STRUT, "CARDINAL")?
        .map(|v| cardinals::<4>(v).ok_or(invalid)).transpose()?;
    let partial = property(text, PARTIAL, "CARDINAL")?
        .map(|v| cardinals::<12>(v).ok_or(invalid)).transpose()?;
    if let Some(fields) = partial {
        let front: [u32; 4] = fields[..4].try_into().unwrap();
        if plain.is_some_and(|p| p != front) || front.iter().enumerate().any(|(i, &n)| {
            let (cross, depth) = if i < 2 { (screen.height, screen.width) } else { (screen.width, screen.height) };
            let start = fields[4 + 2 * i];
            let end = fields[5 + 2 * i];
            n > 0 && (n >= depth || start >= cross || start > end || end > cross)
        }) {
            return Err(invalid.into());
        }
        Ok(front)
    } else {
        Ok(plain.unwrap_or([0; 4]))
    }
}

fn window_props(id: u32) -> Result<String, String> {
    command("xprop", &["-id", &hex(id), PID, CLASS, KIND, STRUT, PARTIAL])
}

fn polybar_pid(props: &str) -> Result<Option<u32>, String> {
    if property(props, CLASS, "STRING")? != Some("\"polybar\", \"Polybar\"")
        || property(props, KIND, "ATOM")? != Some("_NET_WM_WINDOW_TYPE_DOCK")
    {
        return Ok(None);
    }
    let pid = property(props, PID, "CARDINAL")?.and_then(|value| value.parse().ok())
        .filter(|&pid| pid > 1 && pid <= i32::MAX as u32);
    pid.map(Some).ok_or_else(|| "Polybar dock has no verifiable PID".into())
}

fn attrs(id: u32) -> Result<String, String> {
    command("xwininfo", &["-id", &hex(id), "-children", "-stats"])
}

fn map_args(id: u32, pid: u32, shown: bool) -> [String; 8] {
    [
        if shown { "show" } else { "hide" }.into(),
        "-p".into(), pid.to_string(),
        "-n".into(), "polybar".into(),
        "-N".into(), "Polybar".into(),
        hex(id),
    ]
}

fn dock(screen: &Screen, id: u32, process: Target, props: &str) -> Result<(Dock, bool), String> {
    let info = attrs(id)?;
    let invalid = "cannot verify a regular bar is a direct root window with stable geometry";
    if window_id(&info) != Some(id) || field(&info, "Parent window id:").and_then(leading_xid) != Some(screen.root)
        || field(&info, "Class:") != Some("InputOutput")
    {
        return Err(invalid.into());
    }
    let geometry = ["Absolute upper-left X:", "Absolute upper-left Y:", "Width:", "Height:"]
        .map(|key| field(&info, key).and_then(|v| v.parse().ok()));
    let [Some(x), Some(y), Some(w), Some(h)] = geometry else { return Err(invalid.into()); };
    let strut = struts(props, screen)?;
    if strut != [0; 4] && property(props, PARTIAL, "CARDINAL")?.is_none() {
        return Err("regular bar advertises only a legacy strut; bspwm reservation cannot be proven".into());
    }
    Ok((Dock { xid: id, process, geometry: [x, y, w, h], strut }, mapped(&info).ok_or(invalid)?))
}

fn fullscreen_interlock(home: &std::path::Path) -> Result<(), String> {
    match crate::bar_fullscreen::state_status(home)? {
        crate::bar_fullscreen::FullscreenStateStatus::Absent => Ok(()),
        crate::bar_fullscreen::FullscreenStateStatus::StaleSession => Err(
            "stale fullscreen recovery from a previous session is pending; run `vela recover` or `vela bar fullscreen exit` first"
                .into(),
        ),
        crate::bar_fullscreen::FullscreenStateStatus::Active
        | crate::bar_fullscreen::FullscreenStateStatus::Unreadable => {
            Err("fullscreen recovery is pending; run `vela bar fullscreen exit` first".into())
        }
    }
}

impl Desktop<'_, '_> {
    pub(super) fn interlock(&self) -> Result<(), String> { fullscreen_interlock(self.state.root()) }

    pub(super) fn current_dock(&self, screen: &Screen, index: usize, target: Dock) -> Result<bool, String> {
        let props = window_props(target.xid)?;
        if polybar_pid(&props)? != Some(target.process.pid)
            || RegularIdentity::new(self.state.root())?.identify(target.process.pid)? != Some((index, target.process))
        {
            return Err(CONFLICT.into());
        }
        let (window, shown) = dock(screen, target.xid, target.process, &props)?;
        if window != target { return Err(CONFLICT.into()); }
        Ok(shown)
    }

    pub(super) fn same_refresh_screen(&self, screen: &Screen) -> Result<(), String> {
        let support = command("xprop", &["-root", WM_CHECK])?;
        if self.server()? != screen.server || property(&support, WM_CHECK, "WINDOW")?.and_then(xid) != Some(screen.check)
            || bar_reload::wm_identity(screen.wm.pid)? != screen.wm
            || xid(command("bspc", &["query", "-M"])?.trim()) != Some(screen.monitor)
        {
            return Err("the original X session or bspwm monitor changed".into());
        }
        Ok(())
    }
}

impl Session for Desktop<'_, '_> {
    fn mode(&self) -> Result<Option<&'static str>, String> { bar_reload::controller_block(self.state.root()) }

    fn server(&self) -> Result<Server, String> {
        let display = env::var("DISPLAY").map_err(|_| "space needs a local DISPLAY")?;
        let display = display.strip_prefix(':').ok_or("space supports only a local X11 display")?;
        let display = display.strip_suffix(".0").unwrap_or(display);
        let number: u16 = display.parse().ok().filter(|n: &u16| n.to_string() == display)
            .ok_or("space supports only screen zero on a local X11 display")?;
        let path = format!("/tmp/.X11-unix/X{number}");
        let socket = fs::symlink_metadata(&path).map_err(|_| "cannot inspect the local X11 socket")?;
        if !socket.file_type().is_socket() { return Err("local X11 socket is not a socket".into()); }
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").map_err(|_| "cannot read boot identity")?;
        let boot = boot.trim();
        if !super::journal::boot_id(boot) { return Err("invalid boot identity".into()); }
        Ok(Server { boot: boot.into(), display: number, device: socket.dev(), inode: socket.ino() })
    }

    fn old_processes_exited(&self, record: &Journal) -> Result<bool, String> {
        if bar_reload::same_process(record.screen.wm)? { return Ok(false); }
        for dock in record.targets {
            if bar_reload::same_process(dock.process)? { return Ok(false); }
        }
        Ok(true)
    }

    fn screen(&self) -> Result<Screen, String> {
        if env::var_os("BSPWM_SOCKET").is_some_and(|socket| !socket.is_empty()) {
            return Err("space requires bspwm's default socket for this display".into());
        }
        let server = self.server()?;
        let root_info = command("xwininfo", &["-root", "-stats"])?;
        let root = window_id(&root_info).ok_or("cannot identify X root window")?;
        let [Some(width), Some(height)] = ["Width:", "Height:"].map(|key| field(&root_info, key).and_then(|v| v.parse::<u32>().ok()))
            else { return Err("cannot identify X root dimensions".into()); };
        if width == 0 || height == 0 || width > 32767 || height > 32767 { return Err("unsupported X root dimensions".into()); }
        let support = command("xprop", &["-root", WM_CHECK])?;
        let check = property(&support, WM_CHECK, "WINDOW")?.and_then(xid).ok_or("no active X11 window manager identity")?;
        let wm_props = command("xprop", &["-id", &hex(check), WM_CHECK, WM_NAME, PID])?;
        if check == root || property(&wm_props, WM_CHECK, "WINDOW")?.and_then(xid) != Some(check)
            || property(&wm_props, WM_NAME, "UTF8_STRING")? != Some("\"bspwm\"")
        {
            return Err("space requires the verified bspwm window manager".into());
        }
        let pid = property(&wm_props, PID, "CARDINAL")?.and_then(|v| v.parse().ok()).filter(|&n| n > 1)
            .ok_or("invalid bspwm PID")?;
        let wm = bar_reload::wm_identity(pid)?;
        let monitor = xid(command("bspc", &["query", "-M"])?.trim()).ok_or("space requires exactly one bspwm monitor")?;
        let tree = command("bspc", &["query", "-T", "-m", &hex(monitor)])?;
        let geometry = format!(",\"rectangle\":{{\"x\":0,\"y\":0,\"width\":{width},\"height\":{height}}},\"desktops\":[");
        let id = tree.strip_prefix("{\"name\":\"").and_then(|v| v.split_once("\",\"id\":"))
            .and_then(|(_, v)| v.split_once(',')).and_then(|(n, _)| n.parse::<u32>().ok());
        if id != Some(monitor) || !tree.contains(&geometry) || self.server()? != server {
            return Err("space requires one unchanged monitor covering the entire X root".into());
        }
        let ignore_struts = match command("bspc", &["config", "ignore_ewmh_struts"])?.trim() {
            "true" => true,
            "false" => false,
            _ => return Err("cannot verify whether bspwm honors struts".into()),
        };
        Ok(Screen { server, root, check, wm, monitor, width, height, ignore_struts })
    }

    fn focus(&self) -> Result<(), String> {
        self.interlock()?;
        bspwm::ensure_not_fullscreen()
    }

    fn survey(&self, screen: &Screen) -> Result<Survey, String> {
        let tree = command("xwininfo", &["-root", "-children"])?;
        if window_id(&tree) != Some(screen.root) { return Err(CONFLICT.into()); }
        let mut docks = [None; COUNT];
        let mut shown = [false; COUNT];
        let mut foreign = [false; 4];
        let processes = RegularIdentity::new(self.state.root())?;
        for id in children(&tree).ok_or("cannot verify the current X root children")? {
            let props = window_props(id)?;
            if let Some(pid) = polybar_pid(&props)? {
                if let Some((slot, target)) = processes.identify(pid)? {
                    let (current, visible) = dock(screen, id, target, &props)?;
                    if docks[slot].replace(current).is_some() { return Err("multiple X windows match a regular Polybar slot".into()); }
                    shown[slot] = visible;
                    continue;
                }
            }
            let reservation = struts(&props, screen)?;
            if reservation != [0; 4] && mapped(&attrs(id)?).ok_or("cannot verify another dock's viewability")? {
                for (active, n) in foreign.iter_mut().zip(reservation) { *active |= n > 0; }
            }
        }
        let [Some(a), Some(b), Some(c), Some(d), Some(e)] = docks else {
            return Err("could not verify all five regular Polybar root windows".into());
        };
        Ok(Survey { docks: [a, b, c, d, e], shown, foreign })
    }

    fn padding(&self, screen: &Screen, edge: Edge) -> Result<u32, String> {
        if command("bspc", &["config", edge.key()])?.trim() != "0" {
            return Err("the selected edge has custom global padding; it will not be changed".into());
        }
        command("bspc", &["config", "-m", &hex(screen.monitor), edge.key()])?.trim().parse()
            .ok().filter(|&n| n < screen.height / 2).ok_or_else(|| "unsupported bspwm monitor padding".into())
    }

    fn set_padding(&mut self, screen: &Screen, edge: Edge, before: u32, after: u32) -> Result<(), String> {
        self.focus()?;
        if self.mode()?.is_some() { return Err(CONFLICT.into()); }
        if &self.screen()? != screen || self.padding(screen, edge)? != before { return Err(CONFLICT.into()); }
        command("bspc", &["config", "-m", &hex(screen.monitor), edge.key(), &after.to_string()])?;
        if &self.screen()? != screen || self.padding(screen, edge)? != after { return Err("monitor padding readback mismatch".into()); }
        Ok(())
    }

    fn map(&mut self, screen: &Screen, index: usize, target: Dock, shown: bool) -> Result<(), String> {
        self.focus()?;
        if self.mode()?.is_some() || self.server()? != screen.server { return Err(CONFLICT.into()); }
        if self.current_dock(screen, index, target)? == shown {
            return if shown { Ok(()) } else { Err("a regular bar was already unmapped by another action".into()) };
        }
        let args = map_args(target.xid, target.process.pid, shown);
        command("xdo", &args.each_ref().map(String::as_str))?;
        // Mapping through a WM may complete just after xdo exits. Retry only
        // readback, never the mutation.
        for _ in 0..8 {
            if self.current_dock(screen, index, target)? == shown { return Ok(()); }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        Err("regular bar map-state readback mismatch".into())
    }

    fn read(&self) -> Result<Option<Journal>, String> {
        self.state.read_space()?.map(|text| Journal::decode(&text).ok_or("invalid full workspace recovery record".into())).transpose()
    }

    fn write(&mut self, journal: Option<&Journal>) -> Result<(), String> {
        self.state.write_space(journal.map(Journal::encode).as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xwininfo_child_ids_ignore_titles_and_require_the_entire_direct_child_list() {
        let info = concat!(
            "\nxwininfo: Window id: 0x25d (the root window) (has no name)\n\n",
            "  Root window id: 0x25d (the root window) (has no name)\n",
            "  Parent window id: 0x0 (none)\n",
            "     2 children:\n",
            "     0x340000a \"openbox\": (\"polybar\" \"Polybar\") 480x36+1200+15  +1200+15\n",
            "     0x2200001 (has no name): () 1x1+0+0  +0+0\n",
            "\n",
        );
        assert_eq!(window_id(info), Some(0x25d));
        assert_eq!(children(info), Some(vec![0x2200001, 0x340000a]));
        assert_eq!(children(info.strip_suffix('\n').unwrap()), Some(vec![0x2200001, 0x340000a]));
        assert!(children(&info.replace("2 children", "1 child")).is_none());
        assert!(children(&info.replace("2 children", "3 children")).is_none());
        assert!(children(&info.replace("openbox", "title\n     0xdeadbeef forged")).is_none());
        assert!(children(&info.replace("(has no name): ()", "(has no name): ()\n")).is_none());
        assert!(children(&info.replace("0x340000a", "0x2200001")).is_none());
        assert!(children(&format!("{info}\n")).is_none());
        assert_eq!(children("     0 children.\n\n"), Some(vec![]));
        assert_eq!(mapped("  Map State: IsUnMapped\n"), Some(false));
        assert_eq!(mapped("  Map State: IsViewable\n"), Some(true));
        assert_eq!(mapped("  Map State: IsUnviewable\n"), None);
    }

    #[test]
    fn authentic_property_formats_drive_identity_and_strut_checks() {
        let props = concat!(
            "_NET_WM_PID(CARDINAL) = 1234\n",
            "WM_CLASS(STRING) = \"polybar\", \"Polybar\"\n",
            "_NET_WM_WINDOW_TYPE(ATOM) = _NET_WM_WINDOW_TYPE_DOCK\n",
            "_NET_WM_STRUT:  not found.\n",
            "_NET_WM_STRUT_PARTIAL(CARDINAL) = 0, 0, 51, 0, 0, 0, 0, 0, 1000, 1023, 0, 0\n",
            "_NET_SUPPORTING_WM_CHECK(WINDOW): window id # 0xc00004\n",
        );
        let screen = Screen {
            server: Server { boot: String::new(), display: 0, device: 4, inode: 2 },
            root: 7, check: 8, wm: Target { pid: 19, start: 40 }, monitor: 5,
            width: 1024, height: 768, ignore_struts: false,
        };
        assert_eq!(polybar_pid(props).unwrap(), Some(1234));
        assert_eq!(property(props, WM_CHECK, "WINDOW").unwrap().and_then(xid), Some(0xc00004));
        assert_eq!(struts(props, &screen).unwrap(), [0, 0, 51, 0]);
        assert!(struts(&props.replace("1023", "1025"), &screen).is_err());
        assert_eq!(polybar_pid(&props.replace("_TYPE_DOCK", "_TYPE_DIALOG")).unwrap(), None);
        assert!(polybar_pid(&props.replace("1234", "1234, 2")).is_err());
        assert_eq!(map_args(0x340000a, 1234, false), ["hide", "-p", "1234", "-n", "polybar", "-N", "Polybar", "0x340000a"]);
    }

    #[test]
    fn empty_desktop_is_not_fullscreen_while_confirmed_fullscreen_is_blocked() {
        use std::os::unix::fs::PermissionsExt;

        let dir = env::temp_dir().join(format!("vela-space-empty-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let state = dir.join("focused");
        let bspc = dir.join("bspc");
        fs::write(
            &bspc,
            r#"#!/bin/sh
if [ "$1" = "query" ] && [ "$2" = "-N" ] && [ "$3" = "-n" ] && [ "$4" = "focused.fullscreen" ]; then
    if [ -s "$VELA_TEST_STATE" ]; then
        cat "$VELA_TEST_STATE"
        exit 0
    fi
    exit 1
fi
echo "unexpected: $*" >&2
exit 2
"#,
        )
        .unwrap();
        fs::set_permissions(&bspc, fs::Permissions::from_mode(0o700)).unwrap();

        let probe = |content: &str| {
            fs::write(&state, content).unwrap();
            let mut cmd = Command::new(&bspc);
            cmd.args(["query", "-N", "-n", "focused.fullscreen"])
                .env("VELA_TEST_STATE", &state);
            bspwm::check_not_fullscreen_command(cmd)
        };

        // Empty desktop (no focused window) -> allowed.
        probe("").unwrap();
        // Confirmed fullscreen window -> blocked.
        let err = probe("0x400001\n").unwrap_err();
        assert!(err.contains("fullscreen"), "{err}");
        // Unreachable bspwm socket (non-empty stderr) -> fails closed.
        let broken = dir.join("bspc-broken");
        fs::write(&broken, "#!/bin/sh\necho 'Failed to connect to the socket.' >&2\nexit 1\n").unwrap();
        fs::set_permissions(&broken, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(bspwm::check_not_fullscreen_command(Command::new(&broken)).is_err());

        fs::remove_dir_all(&dir).unwrap();
    }
}
