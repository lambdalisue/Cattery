//! The app: its windows, each on a session of its own, the settings they
//! are drawn with, and the Preferences window.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use felis_client_core::config::EffectiveConfig;
use felis_client_core::config_watcher;
use tokio::runtime::Runtime;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Theme, WindowId};

use crate::about;
use crate::appearance::{self, Appearance};
use crate::clipboard;
use crate::keymap::{self, Keymap};
use crate::keys::Command;
use crate::menu::{Listed, Menu, Which};
use crate::palette::{Asked as PaletteAsked, Palette};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use crate::popup::{Asked as PopupAsked, Popup};
use crate::preferences::{Outcome, Page, Preferences, Shown};
use crate::terminal::{Asked, Start, Terminal};
use crate::{notify, opened, place, remembered, roster, session, settings, themes};

/// What reaches the app from outside winit.
#[derive(Debug)]
pub enum Event {
    /// What arrives on the link of the number, for the window attached by it.
    Session(u64, session::Event),
    /// The settings file or the appearance file was written.
    SettingsChanged,
    /// A command chosen from the menu.
    Command(Command),
    /// A program in a session posted a notification.
    Notified(notify::Posted),
    /// Cattery's icon in the Dock was clicked.
    Reopen,
    /// macOS handed Cattery something to open, which [`opened::take`] gives.
    Opened,
}

/// How long Cattery, started for something to open, waits for it to be
/// handed before opening a window as a plain launch does. A Finder service
/// hands its folder within a moment of the launch.
const AWAIT_HANDED: Duration = Duration::from_secs(2);

/// Open a window on a new session of the daemon at `socket`, drawn and
/// started as the settings file at `settings_path` says, in `folder` or
/// else where Cattery was, and run until quit, or elsewhere than on macOS
/// until the last window closes.
pub fn run(
    socket: PathBuf,
    settings_path: Option<PathBuf>,
    folder: Option<PathBuf>,
) -> anyhow::Result<()> {
    if let Some(project) = crate::folders::project() {
        crate::folders::rename_old(project.config_dir());
        crate::folders::rename_old(project.cache_dir());
    }
    let settings = settings_path
        .as_deref()
        .map(load_at_start)
        .unwrap_or_default();
    let appearance = settings_path
        .as_deref()
        .map(|path| load_appearance_at_start(&appearance::path(path)))
        .unwrap_or_default();
    let keymap = settings_path
        .as_deref()
        .map(|path| load_keys(&keymap::path(path)))
        .unwrap_or_default();
    let runtime = Runtime::new()?;
    #[cfg(target_os = "macos")]
    crate::icon::name_outside_bundle();
    let event_loop = {
        let mut builder = EventLoop::<Event>::with_user_event();
        // Cattery's own menu takes the place of winit's.
        #[cfg(target_os = "macos")]
        winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(&mut builder, false);
        builder.build()?
    };
    opened::listen(event_loop.create_proxy());
    if let Some(path) = settings_path.as_deref() {
        for watched in [
            path.to_path_buf(),
            appearance::path(path),
            keymap::path(path),
        ] {
            let proxy = event_loop.create_proxy();
            config_watcher::spawn(runtime.handle(), watched, move || {
                proxy.send_event(Event::SettingsChanged).is_ok()
            });
        }
    }
    let mut app = App {
        proxy: event_loop.create_proxy(),
        runtime,
        socket,
        settings_path,
        drawn: settings.clone(),
        settings,
        appearance,
        keymap,
        system: None,
        terminals: Vec::new(),
        focused: None,
        recent: Vec::new(),
        menu: None,
        palette: None,
        sessions: Vec::new(),
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        popup: None,
        listed_at: None,
        preferences: None,
        started: false,
        folder,
        awaiting: None,
        failure: None,
    };
    event_loop.run_app(&mut app)?;
    app.failure.map_or(Ok(()), Err)
}

/// A settings file felis's reader refuses does not keep Cattery from
/// opening; felis's reader has already said what is wrong with it.
fn load_at_start(path: &Path) -> EffectiveConfig {
    settings::load(path).unwrap_or_else(|err| {
        tracing::warn!(%err, ?path, "the settings were not read; using the defaults");
        EffectiveConfig::default()
    })
}

/// The keys in the file at `path`, over the defaults; what of it does not
/// read is told and left out.
fn load_keys(path: &std::path::Path) -> Keymap {
    let (keymap, problems) = keymap::load(path);
    for problem in problems {
        tracing::warn!(key = %problem.key, reason = %problem.reason, ?path, "a key was not bound");
    }
    keymap
}

/// Where to open the folders and files handed to Cattery since last asked;
/// what is no longer there is left out.
fn handed_folders() -> Vec<PathBuf> {
    opened::take()
        .iter()
        .filter_map(|path| place::opened(path))
        .collect()
}

/// Where the session last in front is kept; nowhere without a home folder.
fn remembered_path() -> Option<PathBuf> {
    crate::folders::project().map(|project| remembered::path(project.cache_dir()))
}

/// An appearance file that does not read leaves the default appearance.
fn load_appearance_at_start(path: &Path) -> Appearance {
    appearance::load(path).unwrap_or_else(|err| {
        tracing::warn!(%err, "the appearance was not read; using the default");
        Appearance::default()
    })
}

struct App {
    runtime: Runtime,
    proxy: EventLoopProxy<Event>,
    socket: PathBuf,
    settings_path: Option<PathBuf>,
    /// The felis settings as the file says them.
    settings: EffectiveConfig,
    appearance: Appearance,
    /// The keys bound to the commands.
    keymap: Keymap,
    /// The system's appearance, where the platform tells it.
    system: Option<Theme>,
    /// The settings with the theme in force under them: what the windows
    /// are drawn with.
    drawn: EffectiveConfig,
    terminals: Vec<Terminal>,
    /// The window last focused, which a window opened "here" opens from.
    focused: Option<WindowId>,
    /// The sessions shown in front, the latest first.
    recent: Vec<u128>,
    menu: Option<Menu>,
    palette: Option<Palette>,
    /// The sessions the daemon kept when they were last listed.
    sessions: Vec<Listed>,
    /// A window's menu, while it is open, and the window it is of.
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    popup: Option<(Popup, WindowId)>,
    /// When the palette last listed the sessions.
    listed_at: Option<Instant>,
    preferences: Option<Preferences>,
    /// Whether the first window was opened.
    started: bool,
    /// Where the first window opens, unless macOS hands Cattery folders to
    /// open; where Cattery was when none.
    folder: Option<PathBuf>,
    /// Until when Cattery, started for a folder still to be handed, waits
    /// for it before opening the first window as a plain launch does.
    awaiting: Option<Instant>,
    failure: Option<anyhow::Error>,
}

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop, start: Start<'_>) -> anyhow::Result<()> {
        let mut terminal = Terminal::open(
            event_loop,
            &self.runtime,
            self.proxy.clone(),
            &self.socket,
            &self.drawn,
            self.appearance.look(self.system),
            start,
        )?;
        terminal.blur(self.appearance.blur);
        terminal.set_frame(self.appearance.frame());
        terminal.hold(self.appearance.columns, self.appearance.rows);
        self.focused = Some(terminal.id());
        self.terminals.push(terminal);
        self.list_sessions();
        Ok(())
    }

    /// Open a window as Cattery starts, in `folder`, or with none on what
    /// the appearance says Cattery starts on.
    fn open_first(
        &mut self,
        event_loop: &ActiveEventLoop,
        folder: Option<&Path>,
    ) -> anyhow::Result<()> {
        let last = self.last_session();
        let start = opened::session(folder, self.appearance.start, last);
        self.open(event_loop, start)
    }

    /// The running session used last: the one last in front in this
    /// Cattery, or else in the one before it.
    fn last_session(&self) -> Option<u128> {
        let listed = match self.runtime.block_on(session::list(&self.socket)) {
            Ok(listed) => listed,
            // No daemon runs yet, so no session is kept.
            Err(err) => {
                tracing::debug!(?err, "the sessions were not listed");
                return None;
            }
        };
        let recent = if self.recent.is_empty() {
            remembered_path()
                .and_then(|path| remembered::read(&path))
                .into_iter()
                .collect()
        } else {
            self.recent.clone()
        };
        roster::previous(&roster::rows(&listed, None), &recent)
    }

    fn command(&mut self, event_loop: &ActiveEventLoop, command: Command, from: Option<WindowId>) {
        let opened = match command {
            Command::Preferences => {
                self.open_preferences(event_loop);
                return;
            }
            Command::About => {
                self.open_preferences(event_loop);
                if let Some(preferences) = self.preferences.as_mut() {
                    preferences.show_page(Page::About);
                }
                return;
            }
            Command::CloseWindow => {
                if let Some(id) = from.or(self.focused) {
                    self.close(event_loop, id);
                }
                return;
            }
            Command::CloseAllWindows => {
                let ids: Vec<WindowId> = self.terminals.iter().map(Terminal::id).collect();
                for id in ids {
                    self.close(event_loop, id);
                }
                return;
            }
            Command::RestartDaemon => {
                if confirm_restart() {
                    self.restart_daemon(event_loop);
                }
                return;
            }
            Command::Reload => {
                self.reload(event_loop);
                return;
            }
            Command::Help | Command::ReportIssue => {
                let url = if command == Command::Help {
                    format!("{}#readme", about::REPOSITORY)
                } else {
                    format!("{}/issues", about::REPOSITORY)
                };
                if let Err(err) = about::command(&about::Target::Url(url)).spawn() {
                    tracing::warn!(?err, "the page was not opened");
                }
                return;
            }
            Command::Palette => {
                self.open_palette(event_loop);
                return;
            }
            Command::Prompt(jump) => {
                if let Some(terminal) = self.terminal_mut(from) {
                    terminal.jump(jump);
                }
                return;
            }
            Command::Find => {
                if let Some(terminal) = self.terminal_mut(from) {
                    terminal.find();
                }
                return;
            }
            Command::Copy => {
                if let Some(text) = self.terminal_mut(from).and_then(|terminal| terminal.copy()) {
                    clipboard::write(&text);
                }
                return;
            }
            Command::Paste => {
                if let Some(text) = clipboard::read()
                    && let Some(terminal) = self.terminal_mut(from)
                {
                    terminal.paste(&text);
                }
                return;
            }
            Command::Zoom(step) => {
                let id = from.or(self.focused);
                let drawn = &self.drawn;
                if let Some(terminal) = self.terminals.iter_mut().find(|t| Some(t.id()) == id) {
                    terminal.zoom(step, drawn);
                }
                return;
            }
            Command::NextSession | Command::PreviousSession => {
                self.step_session(from, command == Command::NextSession);
                return;
            }
            Command::ShowSession(session) => {
                self.show_session(from, session);
                return;
            }
            Command::EndSession => {
                if let Some(session) = self.terminal_mut(from).map(|t| t.session()) {
                    self.end_session(session);
                }
                return;
            }
            Command::EndSessionOf(session) => {
                self.end_session(session);
                return;
            }
            // Leaving the loop closes every window, ending its session.
            Command::Quit => {
                event_loop.exit();
                return;
            }
            Command::NewWindow => self.open(event_loop, Start::New(place::home().as_deref())),
            Command::NewWindowHere => {
                let here = from
                    .or(self.focused)
                    .and_then(|id| self.terminal(id))
                    .and_then(|terminal| place::here(terminal.reported_cwd()))
                    .or_else(place::home);
                self.open(event_loop, Start::New(here.as_deref()))
            }
        };
        if let Err(err) = opened {
            tracing::warn!(?err, "the window did not open");
        }
    }

    /// Show the session after or before the one in the window `from`, in
    /// the order the daemon keeps them, in that window.
    fn step_session(&mut self, from: Option<WindowId>, forward: bool) {
        let Some(current) = self.terminal_mut(from).map(|t| t.session()) else {
            return;
        };
        let listed = match self.runtime.block_on(session::list(&self.socket)) {
            Ok(listed) => listed,
            Err(err) => {
                tracing::warn!(?err, "the sessions were not listed");
                return;
            }
        };
        let ids: Vec<u128> = listed.iter().map(|session| session.id).collect();
        if let Some(next) = roster::neighbour(&ids, current, forward) {
            self.show_session(from, next);
        }
    }

    /// Show the session `id` in the window `from` in place of its own.
    fn show_session(&mut self, from: Option<WindowId>, id: u128) {
        let Some(window) = from.or(self.focused) else {
            return;
        };
        let (runtime, proxy, socket, drawn) =
            (&self.runtime, self.proxy.clone(), &self.socket, &self.drawn);
        if let Some(terminal) = self.terminals.iter_mut().find(|t| t.id() == window)
            && let Err(err) = terminal.switch(runtime, proxy, socket, drawn, id)
        {
            tracing::warn!(?err, "the session was not shown");
        }
        self.note_in_front();
        self.list_sessions();
    }

    /// The session of the window in front, the session in front from now.
    fn note_in_front(&mut self) {
        // Written on every turn to a window, not only when the session in
        // front changes here: another Cattery may have written since.
        if let Some(id) = self.in_front() {
            self.recent.retain(|recent| *recent != id);
            self.recent.insert(0, id);
            if let Some(path) = remembered_path()
                && let Err(err) = remembered::write(&path, id)
            {
                tracing::debug!(?err, ?path, "the session in front was not remembered");
            }
        }
    }

    /// The session the window last focused shows.
    fn in_front(&self) -> Option<u128> {
        self.focused
            .and_then(|id| self.terminal(id))
            .map(Terminal::session)
    }

    /// End the session `id`; the windows showing it close as it ends.
    fn end_session(&mut self, id: u128) {
        if let Err(err) = self.runtime.block_on(session::end(&self.socket, id)) {
            tracing::warn!(?err, "the session was not ended");
        }
        self.list_sessions();
    }

    /// The window `from`, or the one last focused.
    fn terminal_mut(&mut self, from: Option<WindowId>) -> Option<&mut Terminal> {
        let id = from.or(self.focused)?;
        self.terminals
            .iter_mut()
            .find(|terminal| terminal.id() == id)
    }

    fn terminal(&self, id: WindowId) -> Option<&Terminal> {
        self.terminals.iter().find(|terminal| terminal.id() == id)
    }

    /// Close the window `id`; the app ends with its last window, but on
    /// macOS.
    fn close(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        if let Some(at) = self.terminals.iter().position(|t| t.id() == id) {
            self.terminals.swap_remove(at).close(&self.runtime);
        }
        if self.focused == Some(id) {
            self.focused = None;
        }
        self.list_sessions();
        // A Mac app stays in the Dock and the menu bar with no window open,
        // to open the next one from there; elsewhere nothing would show that
        // Cattery still runs.
        if self.terminals.is_empty() && !cfg!(target_os = "macos") {
            event_loop.exit();
        }
    }

    /// Take the settings and appearance files as they now read, and redraw
    /// every window with what differs.
    fn reload(&mut self, event_loop: &ActiveEventLoop) {
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        // Half-typed settings must not throw away the ones in use; felis's
        // reader has already said what is wrong.
        match settings::load(&path) {
            Ok(settings) => self.settings = settings,
            Err(err) => {
                tracing::warn!(%err, ?path, "the settings were not read; keeping those in use")
            }
        }
        match appearance::load(&appearance::path(&path)) {
            Ok(appearance) => self.appearance = appearance,
            Err(err) => tracing::warn!(%err, "the appearance was not read; keeping that in use"),
        }
        self.keymap = load_keys(&keymap::path(&path));
        if let Some(menu) = self.menu.as_mut() {
            menu.rekey(&self.keymap);
        }
        self.list_sessions();
        // A window whose frame a fixed appearance set did not hear the
        // system change meanwhile.
        self.system = event_loop.system_theme().or(self.system);
        self.recolor();
    }

    /// Redraw every window with the settings and the theme in force now.
    fn recolor(&mut self) {
        let colored = self.colored();
        let before = std::mem::replace(&mut self.drawn, colored);
        let look = self.appearance.look(self.system);
        crate::icon::show_in_dock(look);
        for terminal in &mut self.terminals {
            terminal.restyle(&before, &self.drawn);
            terminal.blur(self.appearance.blur);
            terminal.set_icon(look);
            terminal.set_frame(self.appearance.frame());
        }
        if let Some(preferences) = self.preferences.as_mut() {
            preferences.reread(&Shown {
                settings: &self.settings,
                appearance: &self.appearance,
                drawn: &self.drawn,
                system: self.system,
            });
        }
    }

    /// The settings with the theme in force under them, and the window as
    /// the appearance says.
    fn colored(&self) -> EffectiveConfig {
        let name = self.appearance.in_force(self.system);
        let mut colored = match themes::colors(name, &self.themes_dir()) {
            Ok(colors) => colors.under(&self.settings),
            Err(err) => {
                tracing::warn!(%err, "the theme was not read; drawing without it");
                self.settings.clone()
            }
        };
        self.appearance.set_window(&mut colored);
        colored
    }

    fn themes_dir(&self) -> PathBuf {
        self.settings_path
            .as_deref()
            .map(appearance::themes_dir)
            .unwrap_or_default()
    }

    fn shown(&self) -> Shown<'_> {
        Shown {
            settings: &self.settings,
            appearance: &self.appearance,
            drawn: &self.drawn,
            system: self.system,
        }
    }

    /// End every session with the daemon, and open a window on a new one,
    /// which this Cattery starts.
    fn restart_daemon(&mut self, event_loop: &ActiveEventLoop) {
        // Their connections end with the daemon; there is nothing to detach.
        self.terminals.clear();
        self.focused = None;
        self.palette = None;
        if let Err(err) = self.runtime.block_on(session::stop_daemon(&self.socket)) {
            tracing::warn!(?err, "the daemon was not stopped");
        }
        if let Err(err) = self.open(event_loop, Start::New(place::home().as_deref())) {
            self.failure = Some(err);
            event_loop.exit();
        }
    }

    /// Show the menu `which` of the window `id`: the window's at the
    /// pointer, the app's below the title bar's menu button.
    fn pop_up(&mut self, event_loop: &ActiveEventLoop, id: WindowId, which: Which) {
        let Some(terminal) = self.terminals.iter().find(|t| t.id() == id) else {
            return;
        };
        let at = match which {
            Which::Window => None,
            Which::App => Some(terminal.below_menu_button()),
        };
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let _ = event_loop;
            if let Some(menu) = self.menu.as_ref() {
                menu.pop_up(terminal.window(), which, &self.sessions, at);
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let on_screen = at
                .or_else(|| terminal.pointer())
                .and_then(|at| terminal.on_screen(at));
            let lines = crate::menu::lines(which.entries(), &self.sessions);
            match Popup::open(event_loop, &self.runtime, lines, on_screen) {
                Ok(popup) => self.popup = Some((popup, id)),
                Err(err) => tracing::warn!(?err, "the window's menu did not open"),
            }
        }
    }

    /// Bring the palette up, opening it if it is not open.
    fn open_palette(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(palette) = self.palette.as_ref() {
            palette.focus();
        } else {
            let over = self
                .focused
                .and_then(|id| self.terminal(id))
                .and_then(|terminal| {
                    let window = terminal.window();
                    Some((
                        window.outer_position().ok()?,
                        window.outer_size(),
                        window.scale_factor(),
                    ))
                });
            match Palette::open(event_loop, &self.runtime, over) {
                Ok(palette) => self.palette = Some(palette),
                Err(err) => tracing::warn!(?err, "the palette did not open"),
            }
        }
        self.list_sessions();
    }

    /// Show the palette, where it is open, what the daemon keeps now.
    /// Take the sessions the daemon keeps now: for the menus, and the
    /// palette where it is open.
    fn list_sessions(&mut self) {
        let listed = match self.runtime.block_on(session::list(&self.socket)) {
            Ok(listed) => listed,
            Err(err) => {
                tracing::warn!(?err, "the sessions were not listed");
                return;
            }
        };
        let rows = roster::rows(&listed, place::home().as_deref());
        self.sessions = rows
            .iter()
            .map(|row| Listed {
                id: row.id,
                title: row.title.clone(),
            })
            .collect();
        if let Some(menu) = self.menu.as_ref() {
            menu.list(&self.sessions);
        }
        let others = roster::others(rows, self.in_front());
        let previous = roster::previous(&others, &self.recent);
        if let Some(palette) = self.palette.as_mut() {
            self.listed_at = Some(Instant::now());
            palette.show(others, previous);
        }
    }

    fn palette_asked(&mut self, event_loop: &ActiveEventLoop, asked: PaletteAsked) {
        match asked {
            PaletteAsked::Nothing => return,
            PaletteAsked::Closed => {
                self.palette = None;
                return;
            }
            PaletteAsked::Run(command) => {
                self.palette = None;
                self.command(event_loop, command, None);
                return;
            }
            PaletteAsked::Show(id) => {
                self.palette = None;
                match self
                    .focused
                    .filter(|window| self.terminal(*window).is_some())
                {
                    Some(window) => {
                        self.show_session(Some(window), id);
                        if let Some(terminal) = self.terminal(window) {
                            terminal.window().focus_window();
                        }
                    }
                    None => {
                        if let Err(err) = self.open(event_loop, Start::Attach(id)) {
                            tracing::warn!(?err, "the session was not opened");
                        }
                    }
                }
                return;
            }
            PaletteAsked::Open(id) => {
                self.palette = None;
                if let Err(err) = self.open(event_loop, Start::Attach(id)) {
                    tracing::warn!(?err, "the session was not opened");
                }
                return;
            }
            PaletteAsked::End(id) => {
                if let Err(err) = self.runtime.block_on(session::end(&self.socket, id)) {
                    tracing::warn!(?err, "the session was not ended");
                }
            }
        }
        self.list_sessions();
    }

    /// Bring the Preferences window up, opening it if it is not open.
    fn open_preferences(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(preferences) = self.preferences.as_ref() {
            preferences.focus();
            return;
        }
        let Some(path) = self.settings_path.clone() else {
            tracing::warn!("there is no settings file to change: no home directory was found");
            return;
        };
        let shown = self.shown();
        match Preferences::open(event_loop, &self.runtime, path, &shown) {
            Ok(preferences) => self.preferences = Some(preferences),
            Err(err) => tracing::warn!(?err, "the Preferences window did not open"),
        }
    }
}

/// Whether the user means to restart the daemon, which ends every session.
fn confirm_restart() -> bool {
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Restart Cattery's daemon?")
        .set_description(
            "Every session ends, and the programs running in them. A new window opens on a new session.",
        )
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            "Restart".to_owned(),
            "Cancel".to_owned(),
        ))
        .show();
    answer == rfd::MessageDialogResult::Custom("Restart".to_owned())
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;
        // One window shows one session, and macOS's own tabs would group
        // windows without Cattery knowing; its tab bar items go with them.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::ActiveEventLoopExtMacOS as _;
            event_loop.set_allows_automatic_window_tabbing(false);
        }
        self.system = event_loop.system_theme();
        crate::icon::show_in_dock(self.appearance.look(self.system));
        self.drawn = self.colored();
        match Menu::install(self.proxy.clone(), &self.keymap) {
            Ok(menu) => self.menu = Some(menu),
            Err(err) => tracing::warn!(?err, "the menu was not shown"),
        }
        // Launched to open folders, Cattery opens them in place of the first
        // window rather than beside it.
        match opened::first(
            handed_folders(),
            opened::launched_by_default(),
            self.folder.clone(),
        ) {
            opened::First::Open(folders) => {
                for folder in folders {
                    if let Err(err) = self.open_first(event_loop, folder.as_deref()) {
                        self.failure = Some(err);
                        event_loop.exit();
                        return;
                    }
                }
            }
            opened::First::Await => self.awaiting = Some(Instant::now() + AWAIT_HANDED),
        }
        let (socket, proxy) = (self.socket.clone(), self.proxy.clone());
        self.runtime.spawn(async move {
            notify::watch(&socket, |posted| {
                proxy.send_event(Event::Notified(posted)).is_ok()
            })
            .await;
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        if let Some((popup, from)) = self.popup.as_mut().filter(|(popup, _)| popup.id() == id) {
            let from = *from;
            match popup.window_event(&event) {
                PopupAsked::Nothing => {}
                PopupAsked::Closed => self.popup = None,
                PopupAsked::Run(command) => {
                    self.popup = None;
                    self.command(event_loop, command, Some(from));
                }
            }
            return;
        }
        if let Some(palette) = self.palette.as_mut().filter(|palette| palette.id() == id) {
            let asked = palette.window_event(&event, &self.keymap);
            self.palette_asked(event_loop, asked);
            return;
        }
        if let Some(preferences) = self
            .preferences
            .as_mut()
            .filter(|preferences| preferences.id() == id)
        {
            let shown = Shown {
                settings: &self.settings,
                appearance: &self.appearance,
                drawn: &self.drawn,
                system: self.system,
            };
            match preferences.window_event(&event, &shown) {
                Outcome::Nothing => {}
                Outcome::Saved => self.reload(event_loop),
                Outcome::Closed => self.preferences = None,
            }
            return;
        }
        if matches!(event, WindowEvent::Focused(true)) {
            self.focused = Some(id);
            self.note_in_front();
            // A session may have started or ended while Cattery was away.
            self.list_sessions();
        }
        // A window whose frame a fixed appearance set reports that look, not
        // the system's, so the system is asked; the event's look stands in
        // where the system cannot be asked.
        if let WindowEvent::ThemeChanged(theme) = event {
            let system = event_loop.system_theme().or(Some(theme));
            if self.system != system {
                self.system = system;
                self.recolor();
            }
        }
        let Some(terminal) = self.terminals.iter_mut().find(|t| t.id() == id) else {
            return;
        };
        match terminal.window_event(event, &self.keymap) {
            Asked::Nothing => {}
            Asked::Command(command) => self.command(event_loop, command, Some(id)),
            Asked::Menu => self.pop_up(event_loop, id, Which::Window),
            Asked::AppMenu => self.pop_up(event_loop, id, Which::App),
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Session(link, event) => {
                let Some(terminal) = self.terminals.iter_mut().find(|t| t.link_number() == link)
                else {
                    return;
                };
                let session = terminal.session();
                let id = terminal.id();
                match terminal.session_event(event) {
                    Ok(true) => {}
                    Ok(false) => self.close(event_loop, id),
                    Err(err) => {
                        tracing::warn!(?err, session, "the session's screen could not be followed");
                        self.close(event_loop, id);
                    }
                }
            }
            Event::SettingsChanged => self.reload(event_loop),
            Event::Command(command) => self.command(event_loop, command, None),
            Event::Reopen => {
                if self.terminals.is_empty() {
                    let last = self.last_session();
                    match opened::session(None, self.appearance.start, last) {
                        Start::Attach(id) => {
                            if let Err(err) = self.open(event_loop, Start::Attach(id)) {
                                tracing::warn!(?err, "the session was not opened");
                            }
                        }
                        Start::New(_) => self.command(event_loop, Command::NewWindow, None),
                    }
                }
            }
            // Folders handed before the first window are opened in its
            // place, once the app starts.
            Event::Opened if self.started => {
                self.awaiting = None;
                for folder in handed_folders() {
                    if let Err(err) = self.open(event_loop, Start::New(Some(&folder))) {
                        tracing::warn!(?err, ?folder, "the folder was not opened");
                    }
                }
            }
            Event::Opened => {}
            // The window in front already shows what its program said.
            Event::Notified(posted) => {
                if !self
                    .terminals
                    .iter()
                    .any(|terminal| terminal.is_focused() && terminal.session() == posted.session)
                {
                    notify::show(&posted);
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        // Nothing came to open: Cattery was started as a plain launch would.
        if self.awaiting.is_some_and(|until| until <= now) {
            self.awaiting = None;
            if self.terminals.is_empty()
                && let Err(err) = self.open_first(event_loop, self.folder.clone().as_deref())
            {
                tracing::warn!(?err, "the first window did not open");
            }
        }
        let next = self
            .terminals
            .iter_mut()
            .filter_map(|terminal| terminal.blink(now))
            .min();
        // The palette follows sessions that start and end on their own.
        let relist = self
            .listed_at
            .filter(|_| self.palette.is_some())
            .map(|at| at + Duration::from_secs(2));
        if relist.is_some_and(|at| at <= now) {
            self.list_sessions();
        }
        let next = next
            .into_iter()
            .chain(
                self.listed_at
                    .filter(|_| self.palette.is_some())
                    .map(|at| at + Duration::from_secs(2)),
            )
            .chain(self.awaiting)
            .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        for terminal in self.terminals.drain(..) {
            terminal.close(&self.runtime);
        }
    }
}
