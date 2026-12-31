//! Native Windows shell. HWND state is owned by the message-loop thread; workers
//! send owned collector results only. RefCell guards reject reentrant updates.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::{
    attribution, attribution_windows, collector,
    desktop_model::Model,
    history::{self, Store, Summary},
    sampler::Tracker,
    units::bytes,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    io, mem, ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
};

const BG: u32 = rgb(0xF8F8F2);
const WHITE: u32 = rgb(0xFFFFFF);
const TEXT: u32 = rgb(0x26331F);
const MUTED: u32 = rgb(0x5D6756);
const BORDER: u32 = rgb(0xE4E7DA);
const OLIVE: u32 = rgb(0x587529);
const GREEN: u32 = rgb(0x71951E);
const GOLD: u32 = rgb(0xF4BE38);
const LIGHT_GOLD: u32 = rgb(0xEDDA5E);
// A darker shade of the supplied gold keeps a thin data series legible on white.
const UPLOAD_INK: u32 = rgb(0x95670C);
const PAUSE: i32 = 100;
const REFRESH: i32 = 101;
const RESET: i32 = 102;
const ADAPTER: i32 = 103;
const TABLE: i32 = 104;
const PERIOD: i32 = 105;
const DELETE_HISTORY: i32 = 106;
const NETWORK: i32 = 107;
const PILL: i32 = 210;
const TOTAL_RX: i32 = 220;
const TOTAL_TX: i32 = 221;
const TOTAL_ALL: i32 = 222;
const RATE_RX: i32 = 223;
const RATE_TX: i32 = 224;
const QUALITY: i32 = 230;
const APP_STATUS: i32 = 231;
const APP_PERIOD: i32 = 232;
const DETAIL: i32 = 233;
const FOOTER: i32 = 234;
const CHART_MAX: i32 = 235;
const ADAPTER_LABEL: i32 = 236;
const NETWORK_LABEL: i32 = 237;

const fn rgb(hex: u32) -> u32 {
    ((hex >> 16) & 255) | (hex & 0xFF00) | ((hex & 255) << 16)
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

enum Event {
    Sample(
        Result<collector::Snapshot, String>,
        Instant,
        SystemTime,
        String,
    ),
    Apps(
        u32,
        u64,
        Result<attribution_windows::Report, String>,
        Option<String>,
    ),
    History(Option<u64>, u32, Option<String>, Result<Summary, String>),
    Networks(Vec<(String, String)>),
    Deleted(Result<(), String>),
}

#[derive(Clone)]
struct Selection {
    manual: Option<u64>,
    hours: u32,
    paused: bool,
    network: Option<(String, String)>,
}

struct State {
    model: Model,
    controls: HashMap<i32, HWND>,
    fonts: Vec<HFONT>,
    dpi: u32,
    tx: SyncSender<Event>,
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
    app_busy: bool,
    last_apps_refresh: Instant,
    app_session_id: u64,
    report: Option<attribution_windows::Report>,
    combo_ids: Vec<Option<u64>>,
    combo_signature: Vec<(u64, String, bool)>,
    updated: String,
    hours: u32,
    selection: Arc<Mutex<Selection>>,
    clear_history: Arc<AtomicBool>,
    summary: Option<Summary>,
    history_error: Option<String>,
    report_cached: bool,
    report_hours: u32,
    tray_ready: bool,
    taskbar_created: u32,
    networks: Vec<(String, String)>,
    network: Option<(String, String)>,
}

impl Drop for State {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for font in &self.fonts {
            unsafe {
                DeleteObject(*font);
            }
        }
    }
}

impl State {
    fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel(8);
        Self {
            model: Model::new(),
            controls: HashMap::new(),
            fonts: Vec::new(),
            dpi: 96,
            tx,
            rx,
            stop: Arc::new(AtomicBool::new(false)),
            app_busy: false,
            last_apps_refresh: Instant::now() - Duration::from_secs(60),
            app_session_id: 0,
            report: None,
            combo_ids: vec![None],
            combo_signature: Vec::new(),
            updated: "Waiting for a sample".into(),
            hours: 24,
            selection: Arc::new(Mutex::new(Selection {
                manual: None,
                hours: 24,
                paused: false,
                network: None,
            })),
            clear_history: Arc::new(AtomicBool::new(false)),
            summary: None,
            history_error: None,
            report_cached: false,
            report_hours: 24,
            tray_ready: false,
            taskbar_created: 0,
            networks: Vec::new(),
            network: None,
        }
    }
    fn p(&self, value: i32) -> i32 {
        ((value as i64 * self.dpi as i64) / 96) as i32
    }
    unsafe fn text(&self, id: i32, text: &str) {
        if let Some(control) = self.controls.get(&id) {
            SetWindowTextW(*control, wide(text).as_ptr());
        }
    }
    unsafe fn control(
        &mut self,
        hwnd: HWND,
        id: i32,
        class: &str,
        text: &str,
        style: u32,
        font: usize,
    ) -> io::Result<()> {
        let child = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | style,
            0,
            0,
            0,
            0,
            hwnd,
            id as usize as HMENU,
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        );
        if child.is_null() {
            return Err(io::Error::last_os_error());
        }
        self.controls.insert(id, child);
        SendMessageW(child, WM_SETFONT, self.fonts[font] as usize, 1);
        Ok(())
    }
    unsafe fn set_fonts(&mut self) {
        let old = mem::take(&mut self.fonts);
        for (size, weight) in [
            (14, 400),
            (14, 600),
            (26, 600),
            (30, 500),
            (13, 400),
            (18, 600),
            (40, 600),
        ] {
            self.fonts.push(CreateFontW(
                -self.p(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                wide("Segoe UI").as_ptr(),
            ));
        }
        for (&id, &child) in &self.controls {
            let index = match id {
                200 => 2,
                TOTAL_RX | TOTAL_TX => 3,
                TOTAL_ALL => 6,
                240 | 241 => 5,
                RESET | DELETE_HISTORY => 4,
                id if id == crate::tray::EXIT as i32 => 4,
                202 | 206 | 207 | 209 | 226 | 227 | 228 | 229 | QUALITY | APP_STATUS
                | APP_PERIOD | DETAIL | FOOTER | CHART_MAX | ADAPTER_LABEL | NETWORK_LABEL
                | RATE_RX | RATE_TX => 4,
                _ => 0,
            };
            SendMessageW(child, WM_SETFONT, self.fonts[index] as usize, 1);
        }
        for font in old {
            DeleteObject(font);
        }
    }
    unsafe fn init(&mut self, hwnd: HWND) -> io::Result<()> {
        self.dpi = GetDpiForWindow(hwnd).max(96);
        self.set_fonts();
        for (id, text, font) in [
            (200, "DataTrace", 2),
            (202, "Period", 4),
            (ADAPTER_LABEL, "Adapter", 4),
            (NETWORK_LABEL, "Saved network", 4),
            (203, "Downloaded", 0),
            (204, "Uploaded", 0),
            (205, "Total", 0),
            (TOTAL_RX, "—", 3),
            (TOTAL_TX, "—", 3),
            (TOTAL_ALL, "—", 6),
            (RATE_RX, "Waiting for a sample", 4),
            (RATE_TX, "Waiting for a sample", 4),
            (240, "Live traffic", 5),
            (206, "Download", 4),
            (207, "Upload", 4),
            (CHART_MAX, "Waiting for samples", 4),
            (QUALITY, "Waiting for a connection…", 4),
            (241, "Apps", 5),
            (
                APP_STATUS,
                "Windows history · last 24 hours · may be delayed",
                4,
            ),
            (
                APP_PERIOD,
                "Loading the current network's accounting records…",
                4,
            ),
            (
                DETAIL,
                "Select an application to inspect its Windows identity.",
                4,
            ),
            (FOOTER, "Loading saved history…", 4),
            (PILL, "Connecting", 0),
        ] {
            self.control(hwnd, id, "STATIC", text, 0x80, font)?;
        } // SS_LEFT | SS_NOPREFIX
        self.control(
            hwnd,
            PAUSE,
            "BUTTON",
            "&Pause",
            WS_TABSTOP | BS_OWNERDRAW as u32,
            0,
        )?;
        self.control(
            hwnd,
            REFRESH,
            "BUTTON",
            "&Refresh",
            WS_TABSTOP | BS_OWNERDRAW as u32,
            0,
        )?;
        self.control(
            hwnd,
            RESET,
            "BUTTON",
            "&Reset session",
            WS_TABSTOP | BS_OWNERDRAW as u32,
            4,
        )?;
        self.control(
            hwnd,
            ADAPTER,
            "COMBOBOX",
            "Adapter",
            WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
            0,
        )?;
        SendMessageW(
            self.controls[&ADAPTER],
            CB_ADDSTRING,
            0,
            wide("Automatic · default route").as_ptr() as isize,
        );
        SendMessageW(self.controls[&ADAPTER], CB_SETCURSEL, 0, 0);
        self.control(
            hwnd,
            PERIOD,
            "COMBOBOX",
            "Usage window",
            WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
            0,
        )?;
        for (_, label) in history::PERIODS {
            SendMessageW(
                self.controls[&PERIOD],
                CB_ADDSTRING,
                0,
                wide(label).as_ptr() as isize,
            );
        }
        SendMessageW(self.controls[&PERIOD], CB_SETCURSEL, 2, 0);
        self.control(
            hwnd,
            NETWORK,
            "COMBOBOX",
            "Network history",
            WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
            0,
        )?;
        SendMessageW(
            self.controls[&NETWORK],
            CB_ADDSTRING,
            0,
            wide("History: current connection").as_ptr() as isize,
        );
        SendMessageW(self.controls[&NETWORK], CB_SETCURSEL, 0, 0);
        self.control(
            hwnd,
            DELETE_HISTORY,
            "BUTTON",
            "&Delete history",
            WS_TABSTOP | BS_OWNERDRAW as u32,
            4,
        )?;
        self.control(
            hwnd,
            crate::tray::EXIT as i32,
            "BUTTON",
            "E&xit app",
            WS_TABSTOP | BS_OWNERDRAW as u32,
            4,
        )?;
        self.control(
            hwnd,
            TABLE,
            WC_LISTVIEWW_STR,
            "",
            WS_TABSTOP | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS,
            0,
        )?;
        let list = self.controls[&TABLE];
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize,
        );
        SendMessageW(list, LVM_SETBKCOLOR, 0, WHITE as isize);
        SendMessageW(list, LVM_SETTEXTBKCOLOR, 0, WHITE as isize);
        SendMessageW(list, LVM_SETTEXTCOLOR, 0, TEXT as isize);
        for (index, title) in ["App / bucket", "Downloaded", "Uploaded", "Identity"]
            .iter()
            .enumerate()
        {
            let mut name = wide(title);
            let column = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: if index == 1 || index == 2 {
                    LVCFMT_RIGHT
                } else {
                    LVCFMT_LEFT
                },
                cx: self.p(160),
                pszText: name.as_mut_ptr(),
                ..mem::zeroed()
            };
            SendMessageW(list, LVM_INSERTCOLUMNW, index, &column as *const _ as isize);
        }
        // Native dialog navigation follows sibling order. Match the visible
        // reading order after moving Refresh beside the app-usage section.
        let mut previous = HWND_TOP;
        for id in [
            200,
            PILL,
            PAUSE,
            202,
            PERIOD,
            ADAPTER_LABEL,
            ADAPTER,
            RESET,
            205,
            TOTAL_ALL,
            203,
            TOTAL_RX,
            204,
            TOTAL_TX,
            240,
            206,
            RATE_RX,
            207,
            RATE_TX,
            CHART_MAX,
            QUALITY,
            NETWORK_LABEL,
            NETWORK,
            241,
            REFRESH,
            APP_STATUS,
            APP_PERIOD,
            TABLE,
            DETAIL,
            FOOTER,
            DELETE_HISTORY,
            crate::tray::EXIT as i32,
        ] {
            let child = self.controls[&id];
            SetWindowPos(
                child,
                previous,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            previous = child;
        }
        SetTimer(hwnd, 1, 250, None);
        self.layout(hwnd);
        self.refresh_apps();
        let tx = self.tx.clone();
        let stop = self.stop.clone();
        let selection = self.selection.clone();
        let clear_history = self.clear_history.clone();
        thread::spawn(move || {
            let mut database = history::data_path().and_then(|path| Store::open(&path));
            let mut tracker = Tracker::new(Duration::from_secs(2));
            let mut previous_ms = None;
            let mut last_summary = Instant::now() - Duration::from_secs(60);
            let mut last_key = None;
            let mut samples = 0_u32;
            let mut last_selected: Option<(u64, String, String)> = None;
            while !stop.load(Ordering::Relaxed) {
                let choice = match selection.lock() {
                    Ok(choice) => choice.clone(),
                    Err(_) => break,
                };
                let now = Instant::now();
                let wall = SystemTime::now();
                let timestamp = collector::timestamp();
                let now_ms = history::millis(wall).unwrap_or(0);
                if clear_history.swap(false, Ordering::Relaxed) {
                    let result = match database.as_mut() {
                        Ok(db) => db.clear().map_err(|error| error.to_string()),
                        Err(error) => Err(error.to_string()),
                    };
                    let _ = tx.send(Event::Deleted(result));
                    tracker.clear();
                    previous_ms = None;
                    last_key = None;
                }
                let result = collector::snapshot().map_err(|error| error.to_string());
                let mut persistence_error = None;
                let mut selected_adapter = None;
                if let Ok(snapshot) = &result {
                    let selected = choice.manual.or_else(|| {
                        snapshot
                            .adapters
                            .iter()
                            .find(|row| row.up && row.default_route.contains("candidate"))
                            .map(|row| row.id)
                    });
                    selected_adapter = snapshot
                        .adapters
                        .iter()
                        .find(|row| Some(row.id) == selected)
                        .map(|row| (row.history_key(), row.history_name()));
                    if let (Some(id), Some((guid, name))) = (selected, selected_adapter.as_ref()) {
                        last_selected = Some((id, guid.clone(), name.clone()));
                    }
                    if selected_adapter.is_none() {
                        selected_adapter = last_selected
                            .as_ref()
                            .filter(|(id, _, _)| Some(*id) == choice.manual)
                            .map(|(_, guid, name)| (guid.clone(), name.clone()));
                    }
                    if choice.paused {
                        tracker.clear();
                        previous_ms = None;
                    } else {
                        // Store active route candidates plus the explicit selection. Query
                        // one GUID at a time, so virtual layers are never summed together.
                        let rows = snapshot
                            .adapters
                            .iter()
                            .filter(|row| {
                                row.up
                                    && (row.default_route.contains("candidate")
                                        || Some(row.id) == choice.manual)
                            })
                            .cloned()
                            .collect::<Vec<_>>();
                        let values = tracker.observe(&rows, now, wall);
                        match database.as_mut() {
                            Ok(db) => {
                                if let Err(error) = db.record(&rows, &values, previous_ms, now_ms) {
                                    persistence_error = Some(error.to_string());
                                }
                            }
                            Err(error) => persistence_error = Some(error.to_string()),
                        }
                        previous_ms = Some(now_ms);
                    }
                } else {
                    tracker.clear();
                    previous_ms = None;
                }
                let persistence_failed = persistence_error.is_some();
                if let Some(error) = persistence_error {
                    let _ = tx.send(Event::History(
                        choice.manual,
                        choice.hours,
                        choice.network.as_ref().map(|row| row.0.clone()),
                        Err(format!("History unavailable: {error}")),
                    ));
                }
                let key = (
                    choice.hours,
                    choice.manual,
                    selected_adapter.as_ref().map(|row| row.0.clone()),
                    choice.network.clone(),
                );
                if !persistence_failed
                    && (last_key.as_ref() != Some(&key)
                        || last_summary.elapsed() >= Duration::from_secs(10))
                {
                    let summary = match database.as_mut() {
                        Ok(db) => {
                            if let Ok(networks) = db.networks() {
                                let _ = tx.send(Event::Networks(networks));
                            }
                            let adapter = match choice.network.clone().or(selected_adapter) {
                                Some(adapter) => Ok(Some(adapter)),
                                None if choice.manual.is_none() => db.latest_adapter(),
                                None => Ok(None),
                            };
                            match adapter {
                                Ok(Some((guid, name))) => db
                                    .summary(&guid, &name, choice.hours.max(1), now_ms)
                                    .map_err(|error| error.to_string()),
                                Ok(None) => Ok(Summary {
                                    hours: choice.hours.max(1),
                                    ..Summary::default()
                                }),
                                Err(error) => Err(error.to_string()),
                            }
                        }
                        Err(error) => Err(format!("History unavailable: {error}")),
                    };
                    if tx
                        .send(Event::History(
                            choice.manual,
                            choice.hours,
                            choice.network.as_ref().map(|row| row.0.clone()),
                            summary,
                        ))
                        .is_err()
                    {
                        break;
                    }
                    last_summary = Instant::now();
                    last_key = Some(key);
                }
                samples += 1;
                if samples % 1800 == 1 {
                    if let Ok(db) = database.as_mut() {
                        if let Err(error) = db.prune(now_ms) {
                            let _ = tx.send(Event::History(
                                choice.manual,
                                choice.hours,
                                choice.network.as_ref().map(|row| row.0.clone()),
                                Err(format!("History cleanup failed: {error}")),
                            ));
                        }
                    }
                }
                if tx
                    .send(Event::Sample(result, now, wall, timestamp))
                    .is_err()
                {
                    break;
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
        Ok(())
    }
    unsafe fn place(&self, id: i32, x: i32, y: i32, w: i32, h: i32) {
        if let Some(child) = self.controls.get(&id) {
            MoveWindow(
                *child,
                self.p(x),
                self.p(y),
                self.p(w.max(1)),
                self.p(h.max(1)),
                1,
            );
        }
    }
    unsafe fn layout(&self, hwnd: HWND) {
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect);
        let w = rect.right * 96 / self.dpi as i32;
        let h = rect.bottom * 96 / self.dpi as i32;
        let compact = (780 - h).clamp(0, 16);
        self.place(200, 62, 18, 220, 36);
        self.place(PILL, w - 395, 29, 260, 25);
        self.place(PAUSE, w - 116, 23, 92, 36);
        self.place(202, 24, 68, 210, 20);
        self.place(PERIOD, 24, 90, 210, 240);
        self.place(ADAPTER_LABEL, 258, 68, w - 430, 20);
        self.place(ADAPTER, 258, 90, w - 429, 240);
        self.place(RESET, w - 147, 88, 123, 32);

        let inner = w - 48;
        let downloaded = 24 + inner * 44 / 100;
        let uploaded = 24 + inner * 72 / 100;
        self.place(205, 44, 144, downloaded - 64, 22);
        self.place(TOTAL_ALL, 42, 170, downloaded - 62, 52);
        for (x, title, total) in [(downloaded, 203, TOTAL_RX), (uploaded, 204, TOTAL_TX)] {
            self.place(title, x + 20, 154, inner * 28 / 100 - 38, 22);
            self.place(total, x + 18, 184, inner * 28 / 100 - 36, 42);
        }

        self.place(240, 44, 270, 135, 26);
        self.place(206, 216, 265, 155, 19);
        self.place(RATE_RX, 216, 285, 180, 20);
        self.place(207, 423, 265, 155, 19);
        self.place(RATE_TX, 423, 285, 180, 20);
        self.place(CHART_MAX, w - 222, 271, 176, 20);
        self.place(QUALITY, 24, 394 - compact, w - 48, 36);
        self.place(NETWORK_LABEL, w - 415, 396 - compact, 105, 20);
        self.place(NETWORK, w - 305, 388 - compact, 281, 260);
        if self.controls.contains_key(&NETWORK) {
            self.place(QUALITY, 24, 394 - compact, w - 460, 36);
        }
        ShowWindow(
            self.controls[&NETWORK_LABEL],
            if self.controls.contains_key(&NETWORK) {
                SW_SHOW
            } else {
                SW_HIDE
            },
        );

        self.place(241, 24, 438 - compact, w - 200, 27);
        self.place(REFRESH, w - 150, 434 - compact, 126, 34);
        self.place(APP_STATUS, 24, 471 - compact, w - 48, 22);
        self.place(APP_PERIOD, 24, 499 - compact, w - 48, 20);
        self.place(TABLE, 24, 527 - compact, w - 48, h - 635 + compact);
        self.place(DETAIL, 25, h - 98, w - 50, 34);
        self.place(FOOTER, 25, h - 53, w - 290, 42);
        self.place(DELETE_HISTORY, w - 245, h - 48, 126, 30);
        self.place(crate::tray::EXIT as i32, w - 108, h - 48, 84, 30);
        let widths = [w - 482, 128, 128, 154];
        for (i, width) in widths.iter().enumerate() {
            SendMessageW(
                self.controls[&TABLE],
                LVM_SETCOLUMNWIDTH,
                i,
                self.p(*width) as isize,
            );
        }
        // The list is initially created at zero width. Reset any horizontal
        // origin retained while columns were inserted before the first layout.
        SendMessageW(
            self.controls[&TABLE],
            LVM_SCROLL,
            (-10_000isize) as usize,
            0,
        );
        InvalidateRect(self.controls[&TABLE], ptr::null(), 1);
        InvalidateRect(hwnd, ptr::null(), 0);
    }
    unsafe fn clear_apps(&mut self, message: &str) {
        self.report = None;
        self.report_cached = false;
        SendMessageW(self.controls[&TABLE], LVM_DELETEALLITEMS, 0, 0);
        self.text(APP_STATUS, message);
        self.text(
            APP_PERIOD,
            if self.hours == 0 {
                "This session · gaps excluded"
            } else {
                "Windows accounting"
            },
        );
        self.text(DETAIL, "");
    }
    unsafe fn sync_app_session(&mut self) {
        if self.app_session_id != self.model.session_id {
            self.app_session_id = self.model.session_id;
            self.clear_apps("Loading session usage…");
            self.last_apps_refresh = Instant::now() - Duration::from_secs(60);
            self.refresh_apps();
        }
    }
    unsafe fn refresh_apps(&mut self) {
        if self.app_busy {
            return;
        }
        self.last_apps_refresh = Instant::now();
        let hours = self.hours;
        let session_id = self.model.session_id;
        let intervals = self.model.app_intervals.clone();
        let scope = self.model.app_scope.clone();
        if hours == 0 && (intervals.is_empty() || scope.is_none()) {
            self.clear_apps("Waiting for session measurements…");
            return;
        }
        self.app_busy = true;
        self.text(REFRESH, "Refreshing…");
        EnableWindow(self.controls[&REFRESH], 0);
        self.text(
            APP_STATUS,
            if self.report.is_some() {
                "Refreshing… Previous result shown."
            } else {
                "Reading Windows usage…"
            },
        );
        let tx = self.tx.clone();
        thread::spawn(move || {
            if hours == 0 {
                let result = match scope {
                    Some((guid, ssid)) => attribution_windows::collect_session(
                        &intervals,
                        &guid,
                        ssid.as_deref(),
                        Duration::from_secs(20),
                    ),
                    None => Err(io::Error::other("Session network unavailable")),
                }
                .map_err(|error| error.to_string());
                // A saved historical report is never substituted for a session.
                let _ = tx.send(Event::Apps(hours, session_id, result, None));
                return;
            }
            let options = attribution::Options {
                hours,
                timeout: Duration::from_secs(20),
                csv: None,
                end_utc: None,
            };
            let now = history::millis(SystemTime::now()).unwrap_or(0);
            let mut database = history::data_path().and_then(|path| Store::open(&path));
            let (result, note) = match attribution_windows::collect(&options) {
                Ok(report) => {
                    let note = match database.as_mut() {
                        Ok(db) => db
                            .save_report(hours, &report, now)
                            .err()
                            .map(|error| format!("App history not saved: {error}")),
                        Err(error) => Some(format!("App history not saved: {error}")),
                    };
                    (Ok(report), note)
                }
                Err(error) => match database
                    .as_ref()
                    .ok()
                    .and_then(|db| db.cached_report(hours, now).ok().flatten())
                {
                    Some(report) => (
                        Ok(report),
                        Some(format!("Saved Windows result; refresh failed: {error}")),
                    ),
                    None => (Err(error.to_string()), None),
                },
            };
            let _ = tx.send(Event::Apps(hours, session_id, result, note));
        });
    }
    unsafe fn update_combo(&mut self) {
        let signature = self
            .model
            .adapters
            .iter()
            .map(|row| (row.id, row.history_name(), row.up))
            .collect::<Vec<_>>();
        if signature == self.combo_signature {
            return;
        }
        self.combo_signature = signature;
        let combo = self.controls[&ADAPTER];
        SendMessageW(combo, CB_RESETCONTENT, 0, 0);
        SendMessageW(
            combo,
            CB_ADDSTRING,
            0,
            wide("Automatic · default route").as_ptr() as isize,
        );
        self.combo_ids = vec![None];
        for row in &self.model.adapters {
            // Keep native filter layers out of the chooser; physical/virtual adapters remain available.
            if row.name.contains("-0000") || row.kind == "loopback" {
                continue;
            }
            let label = format!(
                "{}{}",
                row.history_name(),
                if row.up { "" } else { " (disconnected)" }
            );
            SendMessageW(combo, CB_ADDSTRING, 0, wide(&label).as_ptr() as isize);
            self.combo_ids.push(Some(row.id));
        }
        if let Some(manual) = self.model.manual {
            if !self.combo_ids.contains(&Some(manual)) {
                SendMessageW(
                    combo,
                    CB_ADDSTRING,
                    0,
                    wide("Selected adapter (unavailable)").as_ptr() as isize,
                );
                self.combo_ids.push(Some(manual));
            }
        }
        let selected = self
            .combo_ids
            .iter()
            .position(|id| *id == self.model.manual)
            .unwrap_or(0);
        SendMessageW(combo, CB_SETCURSEL, selected, 0);
    }
    unsafe fn update_metrics(&self) {
        let session = self.hours == 0;
        EnableWindow(self.controls[&NETWORK], (!session) as i32);
        let available = if session {
            self.model.selected.is_some()
        } else {
            self.history_error.is_none()
                && self
                    .summary
                    .as_ref()
                    .is_some_and(|value| value.hours == self.hours && value.intervals > 0)
        };
        let (received, sent) = if session {
            (self.model.received, self.model.sent)
        } else {
            self.summary
                .as_ref()
                .map(|value| (value.received, value.sent))
                .unwrap_or_default()
        };
        self.text(
            TOTAL_RX,
            &if available {
                bytes(received)
            } else {
                "—".into()
            },
        );
        self.text(TOTAL_TX, &if available { bytes(sent) } else { "—".into() });
        self.text(
            TOTAL_ALL,
            &if available {
                bytes(received + sent)
            } else {
                "—".into()
            },
        );
        self.text(
            RATE_RX,
            &crate::ui_presentation::rate(self.model.rates.map(|value| value.0)),
        );
        self.text(
            RATE_TX,
            &crate::ui_presentation::rate(self.model.rates.map(|value| value.1)),
        );
        let selected = self
            .model
            .adapters
            .iter()
            .find(|row| Some(row.id) == self.model.selected);
        self.text(
            QUALITY,
            if selected.is_some_and(|row| row.up && row.kind == "Wi-Fi" && row.wifi_ssid.is_none())
            {
                "Wi-Fi name unavailable"
            } else {
                crate::ui_presentation::measurement_note(&self.model.quality)
            },
        );
        let name = self
            .model
            .adapters
            .iter()
            .find(|row| Some(row.id) == self.model.selected);
        self.text(
            PILL,
            &if self.model.paused {
                "●  Paused".into()
            } else if let Some(row) = name {
                format!(
                    "●  {}",
                    if row.up {
                        row.wifi_ssid.as_deref().unwrap_or(row.name.as_str())
                    } else {
                        "Disconnected"
                    }
                )
            } else {
                "○  Disconnected".into()
            },
        );
        self.text(
            PAUSE,
            if self.model.paused {
                "&Resume"
            } else {
                "&Pause"
            },
        );
        let footer = if let Some(error) = &self.history_error {
            format!("History not saved · {error}")
        } else if let Some(summary) = self
            .summary
            .as_ref()
            .filter(|value| value.hours == self.hours)
        {
            match summary.first_utc_ms {
                Some(first) => {
                    let start = attribution_windows::unix_millis_utc(first)
                        .unwrap_or_else(|_| "unknown".into());
                    format!(
                        "{} · from {} UTC · gaps excluded",
                        summary.adapter_name,
                        start.get(..16).unwrap_or(&start).replace('T', " ")
                    )
                }
                None => "No saved measurements in this period.".into(),
            }
        } else {
            "".into()
        };
        self.text(FOOTER, &footer);
        self.text(
            CHART_MAX,
            &crate::ui_presentation::chart_scale(self.model.history.iter().copied()),
        );
    }
    unsafe fn show_apps(&mut self) {
        if let Some(report) = self.report.as_mut() {
            attribution::sort_records(&mut report.records);
        }
        let table = self.controls[&TABLE];
        SendMessageW(table, LVM_DELETEALLITEMS, 0, 0);
        let Some(report) = &self.report else {
            return;
        };
        for (i, row) in report.records.iter().enumerate() {
            let (label, source) = row.label();
            let values = [
                label.to_string(),
                bytes(row.received.into()),
                bytes(row.sent.into()),
                crate::ui_presentation::identity_source(source).into(),
            ];
            for (column, value) in values.iter().enumerate() {
                let mut text = wide(value);
                let item = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: i as i32,
                    iSubItem: column as i32,
                    pszText: text.as_mut_ptr(),
                    ..mem::zeroed()
                };
                SendMessageW(
                    table,
                    if column == 0 {
                        LVM_INSERTITEMW
                    } else {
                        LVM_SETITEMTEXTW
                    },
                    i,
                    &item as *const _ as isize,
                );
            }
        }
        self.text(
            APP_STATUS,
            &format!(
                "{}{} Windows records · {} · {} · may lag",
                if self.report_cached { "Saved · " } else { "" },
                report.records.len(),
                report.profile_name,
                if self.report_hours == 0 {
                    "This session".into()
                } else {
                    format!("{} h", self.report_hours)
                },
            ),
        );
        self.text(
            APP_PERIOD,
            &format!(
                "{} → {} UTC{}",
                report
                    .start_utc
                    .get(..19)
                    .unwrap_or(&report.start_utc)
                    .replace('T', " "),
                report
                    .end_utc
                    .get(..19)
                    .unwrap_or(&report.end_utc)
                    .replace('T', " "),
                if self.report_hours == 0 {
                    " · gaps excluded"
                } else {
                    ""
                },
            ),
        );
        let sums = report.records.iter().fold((0u128, 0u128), |(rx, tx), row| {
            (rx + row.received as u128, tx + row.sent as u128)
        });
        let residual = match report.aggregate.as_ref() {
            Ok((rx, tx)) => {
                let value = (*rx as i128 + *tx as i128) - (sums.0 as i128 + sums.1 as i128);
                format!(
                    "OS difference: {}{}",
                    if value < 0 { "−" } else { "" },
                    bytes(value.unsigned_abs())
                )
            }
            Err(_) => "OS comparison unavailable".into(),
        };
        self.text(DETAIL, &residual);
    }
    unsafe fn poll(&mut self, hwnd: HWND) {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            changed = true;
            match event {
                Event::Sample(result, now, wall, timestamp) => {
                    self.updated = timestamp;
                    match result {
                        Ok(snapshot) => {
                            let route_warning = snapshot.route_warning.clone();
                            self.model.observe(snapshot.adapters, now, wall);
                            self.sync_app_session();
                            if self.network.is_none() {
                                let key = self
                                    .model
                                    .adapters
                                    .iter()
                                    .find(|row| Some(row.id) == self.model.selected)
                                    .map(|row| row.history_key());
                                if self.summary.as_ref().is_some_and(|summary| {
                                    key.as_ref().is_some_and(|key| *key != summary.adapter_guid)
                                }) {
                                    self.summary = None;
                                }
                            }
                            if let Some(warning) = route_warning {
                                self.model.quality =
                                    format!("Route status unavailable · {warning}");
                            }
                            self.update_combo();
                        }
                        Err(error) => self
                            .model
                            .failed(format!("Measurement unavailable · {error}")),
                    }
                    self.update_metrics();
                }
                Event::Networks(networks) => {
                    if networks != self.networks {
                        self.networks = networks;
                        let combo = self.controls[&NETWORK];
                        SendMessageW(combo, CB_RESETCONTENT, 0, 0);
                        SendMessageW(
                            combo,
                            CB_ADDSTRING,
                            0,
                            wide("History: current connection").as_ptr() as isize,
                        );
                        for (_, name) in &self.networks {
                            SendMessageW(combo, CB_ADDSTRING, 0, wide(name).as_ptr() as isize);
                        }
                        let index = self
                            .network
                            .as_ref()
                            .and_then(|selected| {
                                self.networks.iter().position(|row| row.0 == selected.0)
                            })
                            .map_or(0, |i| i + 1);
                        if index == 0 && self.network.is_some() {
                            self.network = None;
                            self.summary = None;
                            if let Ok(mut selection) = self.selection.lock() {
                                selection.network = None;
                            }
                        }
                        SendMessageW(combo, CB_SETCURSEL, index, 0);
                    }
                }
                Event::History(manual, hours, network, result) => {
                    if manual != self.model.manual
                        || hours != self.hours
                        || network != self.network.as_ref().map(|row| row.0.clone())
                    {
                        continue;
                    }
                    match result {
                        Ok(summary) if summary.hours == self.hours => {
                            self.summary = Some(summary);
                            self.history_error = None;
                        }
                        Ok(_) => {}
                        Err(error) => self.history_error = Some(error),
                    }
                    self.update_metrics();
                }
                Event::Deleted(result) => match result {
                    Ok(()) => {
                        self.summary = None;
                        self.text(FOOTER, "Saved history deleted · recording new intervals");
                    }
                    Err(error) => {
                        self.history_error = Some(format!("Deletion failed: {error}"));
                        MessageBoxW(
                            hwnd,
                            wide(&format!("Saved history could not be deleted.\n\n{error}"))
                                .as_ptr(),
                            wide("DataTrace history").as_ptr(),
                            MB_OK | MB_ICONERROR,
                        );
                    }
                },
                Event::Apps(hours, session_id, result, note) => {
                    self.app_busy = false;
                    self.text(REFRESH, "&Refresh");
                    EnableWindow(self.controls[&REFRESH], 1);
                    if hours != self.hours || session_id != self.model.session_id {
                        self.refresh_apps();
                        continue;
                    }
                    match result {
                        Ok(mut report) => {
                            attribution::sort_records(&mut report.records);
                            self.report = Some(report);
                            self.report_hours = hours;
                            self.report_cached = note
                                .as_ref()
                                .is_some_and(|note| note.starts_with("Saved Windows result"));
                            self.show_apps();
                            if hours == 0
                                && self
                                    .report
                                    .as_ref()
                                    .is_some_and(|report| report.records.is_empty())
                            {
                                self.text(APP_STATUS, "Waiting for Windows session usage…");
                            }
                            if let Some(note) = note {
                                self.text(DETAIL, &note);
                            }
                        }
                        Err(error) => {
                            if self.report.is_some() {
                                self.text(APP_STATUS, "Refresh failed. Previous result shown.");
                                // Preserve the previous result's displayed UTC window.
                                self.text(DETAIL, &error);
                            } else {
                                self.text(
                                    APP_STATUS,
                                    "Windows usage unavailable. Refresh to retry.",
                                );
                                self.text(APP_PERIOD, &error);
                                self.text(DETAIL, "");
                            }
                        }
                    }
                }
            }
        }
        if changed {
            InvalidateRect(hwnd, ptr::null(), 0);
        }
    }
}

const WC_LISTVIEWW_STR: &str = "SysListView32";

unsafe fn fill(dc: HDC, rect: &RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(dc, rect, brush);
    DeleteObject(brush);
}
unsafe fn rounded(dc: HDC, rect: RECT, color: u32, border: u32, radius: i32) {
    let brush = CreateSolidBrush(color);
    let pen = CreatePen(PS_SOLID, 1, border);
    let old_brush = SelectObject(dc, brush);
    let old_pen = SelectObject(dc, pen);
    RoundRect(
        dc,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius,
        radius,
    );
    SelectObject(dc, old_pen);
    SelectObject(dc, old_brush);
    DeleteObject(pen);
    DeleteObject(brush);
}
unsafe fn line(dc: HDC, points: &[POINT], color: u32, width: i32) {
    if points.len() < 2 {
        return;
    }
    let pen = CreatePen(PS_SOLID, width, color);
    let old = SelectObject(dc, pen);
    Polyline(dc, points.as_ptr(), points.len() as i32);
    SelectObject(dc, old);
    DeleteObject(pen);
}
unsafe fn chart_segment(dc: HDC, points: &[POINT], color: u32, width: i32, dashed: bool) {
    if points.is_empty() {
        return;
    }
    if points.len() == 1 {
        let point = points[0];
        let r = width.max(2);
        rounded(
            dc,
            RECT {
                left: point.x - r,
                top: point.y - r,
                right: point.x + r + 1,
                bottom: point.y + r + 1,
            },
            color,
            color,
            r * 2,
        );
        return;
    }
    if dashed {
        let brush = LOGBRUSH {
            lbStyle: BS_SOLID as u32,
            lbColor: color,
            lbHatch: 0,
        };
        let pattern = [4, 3];
        let pen = ExtCreatePen(
            (PS_GEOMETRIC | PS_USERSTYLE | PS_ENDCAP_FLAT | PS_JOIN_ROUND) as u32,
            width.max(1) as u32,
            &brush,
            pattern.len() as u32,
            pattern.as_ptr(),
        );
        if pen.is_null() {
            line(dc, points, color, width);
            return;
        }
        let old = SelectObject(dc, pen);
        SetBkMode(dc, TRANSPARENT as i32);
        Polyline(dc, points.as_ptr(), points.len() as i32);
        SelectObject(dc, old);
        DeleteObject(pen);
    } else {
        line(dc, points, color, width);
    }
}
unsafe fn paint(hwnd: HWND, state: Option<&State>) {
    let mut ps = PAINTSTRUCT::default();
    let target = BeginPaint(hwnd, &mut ps);
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect);
    let dc = CreateCompatibleDC(target);
    let bitmap = CreateCompatibleBitmap(target, rect.right.max(1), rect.bottom.max(1));
    let old = SelectObject(dc, bitmap);
    fill(dc, &rect, BG);
    if let Some(state) = state {
        let p = |value| state.p(value);
        let w = rect.right * 96 / state.dpi as i32;
        let h = rect.bottom * 96 / state.dpi as i32;
        let compact = (780 - h).clamp(0, 16);
        let inner = w - 48;
        rounded(
            dc,
            RECT {
                left: p(24),
                top: p(130),
                right: p(w - 24),
                bottom: p(242),
            },
            WHITE,
            BORDER,
            p(12),
        );
        for x in [24 + inner * 44 / 100, 24 + inner * 72 / 100] {
            line(
                dc,
                &[POINT { x: p(x), y: p(154) }, POINT { x: p(x), y: p(222) }],
                BORDER,
                1,
            );
        }
        rounded(
            dc,
            RECT {
                left: p(24),
                top: p(258),
                right: p(w - 24),
                bottom: p(384 - compact),
            },
            WHITE,
            BORDER,
            p(12),
        );
        rounded(
            dc,
            RECT {
                left: p(25),
                top: p(27),
                right: p(49),
                bottom: p(51),
            },
            OLIVE,
            OLIVE,
            p(7),
        );
        line(
            dc,
            &[
                POINT { x: p(29), y: p(42) },
                POINT { x: p(34), y: p(42) },
                POINT { x: p(37), y: p(34) },
                POINT { x: p(41), y: p(40) },
                POINT { x: p(46), y: p(34) },
            ],
            LIGHT_GOLD,
            p(2).max(1),
        );

        // Line styles and labels identify each series without color alone.
        line(
            dc,
            &[
                POINT {
                    x: p(199),
                    y: p(275),
                },
                POINT {
                    x: p(209),
                    y: p(275),
                },
            ],
            GREEN,
            p(2).max(1),
        );
        for x in [406, 413] {
            line(
                dc,
                &[
                    POINT { x: p(x), y: p(275) },
                    POINT {
                        x: p(x + 3),
                        y: p(275),
                    },
                ],
                UPLOAD_INK,
                p(2).max(1),
            );
        }
        let top = 310;
        let bottom = 362 - compact;
        for y in [top, bottom] {
            line(
                dc,
                &[
                    POINT { x: p(44), y: p(y) },
                    POINT {
                        x: p(w - 44),
                        y: p(y),
                    },
                ],
                BORDER,
                1,
            );
        }
        let max = state
            .model
            .history
            .iter()
            .flatten()
            .filter(|point| {
                point.0.is_finite() && point.1.is_finite() && point.0 >= 0.0 && point.1 >= 0.0
            })
            .map(|point| point.0.max(point.1))
            .fold(1.0_f64, f64::max);
        for (channel, color) in [(0, GREEN), (1, UPLOAD_INK)] {
            let mut segment = Vec::new();
            let offset = 60usize.saturating_sub(state.model.history.len());
            for (index, point) in state.model.history.iter().enumerate() {
                if let Some(point) = point.filter(|point| {
                    point.0.is_finite() && point.1.is_finite() && point.0 >= 0.0 && point.1 >= 0.0
                }) {
                    let value = if channel == 0 { point.0 } else { point.1 };
                    segment.push(POINT {
                        x: p(44 + ((offset + index) as i32 * (w - 88)) / 59),
                        y: p(bottom - (value / max * (bottom - top) as f64) as i32),
                    });
                } else {
                    chart_segment(dc, &segment, color, p(2).max(1), channel == 1);
                    segment.clear();
                }
            }
            chart_segment(dc, &segment, color, p(2).max(1), channel == 1);
        }
    }
    BitBlt(target, 0, 0, rect.right, rect.bottom, dc, 0, 0, SRCCOPY);
    SelectObject(dc, old);
    DeleteObject(bitmap);
    DeleteDC(dc);
    EndPaint(hwnd, &ps);
}

unsafe fn button(item: &DRAWITEMSTRUCT) {
    let primary = item.CtlID as i32 == PAUSE;
    let disabled = item.itemState & ODS_DISABLED != 0;
    let selected = item.itemState & ODS_SELECTED != 0;
    let color = if disabled {
        BORDER
    } else if primary {
        if selected { GREEN } else { OLIVE }
    } else if selected {
        BG
    } else {
        WHITE
    };
    rounded(
        item.hDC,
        item.rcItem,
        color,
        if primary { color } else { BORDER },
        10,
    );
    let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT;
    let old = SelectObject(item.hDC, font);
    SetBkMode(item.hDC, TRANSPARENT as i32);
    SetTextColor(
        item.hDC,
        if disabled {
            MUTED
        } else if primary {
            WHITE
        } else {
            TEXT
        },
    );
    let mut text = [0u16; 128];
    GetWindowTextW(item.hwndItem, text.as_mut_ptr(), 128);
    let mut rect = item.rcItem;
    DrawTextW(
        item.hDC,
        text.as_ptr(),
        -1,
        &mut rect,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    if item.itemState & ODS_FOCUS != 0 {
        InflateRect(&mut rect, -4, -4);
        DrawFocusRect(item.hDC, &rect);
    }
    SelectObject(item.hDC, old);
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    if message == WM_CTLCOLORSTATIC {
        let id = GetDlgCtrlID(lparam as HWND);
        let dc = wparam as HDC;
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(
            dc,
            match id {
                TOTAL_RX | TOTAL_TX | TOTAL_ALL | 200 | 240 | 241 => TEXT,
                PILL => OLIVE,
                _ => MUTED,
            },
        );
        let on_card = matches!(
            id,
            203 | 204
                | 205
                | 206
                | 207
                | TOTAL_RX
                | TOTAL_TX
                | TOTAL_ALL
                | RATE_RX
                | RATE_TX
                | 240
                | CHART_MAX
        );
        SetDCBrushColor(dc, if on_card { WHITE } else { BG });
        return GetStockObject(DC_BRUSH) as isize;
    }
    if message == WM_DRAWITEM {
        button(&*(lparam as *const DRAWITEMSTRUCT));
        return 1;
    }
    if message == WM_GETMINMAXINFO {
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let info = &mut *(lparam as *mut MINMAXINFO);
        info.ptMinTrackSize = POINT {
            x: 860 * dpi / 96,
            y: 780 * dpi / 96,
        };
        return 0;
    }
    if message == WM_ERASEBKGND {
        return 1;
    }
    if message == WM_DESTROY {
        crate::tray::remove(hwnd);
        KillTimer(hwnd, 1);
        PostQuitMessage(0);
        return 0;
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let holder = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<State>;
    if !holder.is_null() {
        if message == crate::tray::CALLBACK {
            crate::tray::callback(hwnd, (lparam as u32) & 0xffff);
            return 0;
        }
        let cell = &*holder;
        if message == WM_PAINT {
            let state = cell.try_borrow().ok();
            paint(hwnd, state.as_deref());
            return 0;
        }
        if let Ok(mut state) = cell.try_borrow_mut() {
            if state.taskbar_created != 0 && message == state.taskbar_created {
                state.tray_ready = crate::tray::add(hwnd);
                if !state.tray_ready {
                    crate::tray::show(hwnd);
                }
                return 0;
            }
            match message {
                WM_CREATE => {
                    state.taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
                    state.tray_ready = crate::tray::add(hwnd);
                    if let Err(error) = state.init(hwnd) {
                        show_error(&error.to_string());
                        return -1;
                    }
                    return 0;
                }
                WM_SIZE => {
                    if wparam == SIZE_MINIMIZED as usize && state.tray_ready {
                        ShowWindow(hwnd, SW_HIDE);
                        return 0;
                    }
                    state.layout(hwnd);
                    return 0;
                }
                WM_DPICHANGED => {
                    state.dpi = (wparam & 0xffff) as u32;
                    state.set_fonts();
                    let rect = &*(lparam as *const RECT);
                    SetWindowPos(
                        hwnd,
                        ptr::null_mut(),
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    state.layout(hwnd);
                    return 0;
                }
                WM_TIMER => {
                    state.poll(hwnd);
                    if state.hours == 0
                        && !state.app_busy
                        && state.last_apps_refresh.elapsed() >= Duration::from_secs(10)
                    {
                        state.refresh_apps();
                    }
                    return 0;
                }
                WM_COMMAND => {
                    let id = (wparam & 0xffff) as i32;
                    let code = (wparam >> 16) as u32;
                    match id {
                        value if value == crate::tray::SHOW as i32 => crate::tray::show(hwnd),
                        value if value == crate::tray::EXIT as i32 => {
                            state.stop.store(true, Ordering::Relaxed);
                            DestroyWindow(hwnd);
                        }
                        PAUSE => {
                            state.model.pause();
                            if let Ok(mut selection) = state.selection.lock() {
                                selection.paused = state.model.paused;
                            }
                            state.update_metrics();
                        }
                        RESET => {
                            state.model.reset();
                            state.sync_app_session();
                            state.update_metrics();
                        }
                        DELETE_HISTORY => {
                            let answer = MessageBoxW(hwnd, wide("Delete all locally saved DataTrace history?\n\nWindows accounting records will not be changed. New samples will start a fresh saved history.").as_ptr(), wide("Delete DataTrace history").as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2);
                            if answer == IDYES {
                                state.clear_history.store(true, Ordering::Relaxed);
                                state.summary = None;
                                state.text(FOOTER, "Deleting saved history…");
                            }
                        }
                        PERIOD if code == CBN_SELCHANGE => {
                            let index =
                                SendMessageW(state.controls[&PERIOD], CB_GETCURSEL, 0, 0) as usize;
                            if let Some((hours, _)) = history::PERIODS.get(index) {
                                state.hours = *hours;
                                state.clear_apps("Loading app usage for the selected window…");
                                state.summary = None;
                                if let Ok(mut selection) = state.selection.lock() {
                                    selection.hours = *hours;
                                }
                                state.update_metrics();
                                state.refresh_apps();
                            }
                        }
                        REFRESH => state.refresh_apps(),
                        NETWORK if code == CBN_SELCHANGE => {
                            let index =
                                SendMessageW(state.controls[&NETWORK], CB_GETCURSEL, 0, 0) as usize;
                            state.network = index
                                .checked_sub(1)
                                .and_then(|i| state.networks.get(i))
                                .cloned();
                            state.summary = None;
                            if let Ok(mut selection) = state.selection.lock() {
                                selection.network = state.network.clone();
                            }
                            state.update_metrics();
                        }
                        ADAPTER if code == CBN_SELCHANGE => {
                            let index =
                                SendMessageW(state.controls[&ADAPTER], CB_GETCURSEL, 0, 0) as usize;
                            if let Some(id) = state.combo_ids.get(index).copied() {
                                state.model.select(id);
                                state.sync_app_session();
                                state.summary = None;
                                if let Ok(mut selection) = state.selection.lock() {
                                    selection.manual = id;
                                }
                                state.update_metrics();
                            }
                        }
                        _ => {}
                    }
                    InvalidateRect(hwnd, ptr::null(), 0);
                    return 0;
                }
                WM_NOTIFY => {
                    let header = &*(lparam as *const NMHDR);
                    if header.idFrom == TABLE as usize && header.code == LVN_ITEMCHANGED {
                        let item = &*(lparam as *const NMLISTVIEW);
                        if item.iItem >= 0 && item.uNewState & LVIS_SELECTED != 0 {
                            if let Some(row) = state
                                .report
                                .as_ref()
                                .and_then(|report| report.records.get(item.iItem as usize))
                            {
                                state.text(DETAIL, &format!("Windows ID: {}", row.id));
                            }
                        }
                    }
                }
                WM_CLOSE => {
                    if state.tray_ready {
                        ShowWindow(hwnd, SW_HIDE);
                    } else {
                        DestroyWindow(hwnd);
                    }
                    return 0;
                }
                WM_QUERYENDSESSION => return 1,
                WM_ENDSESSION if wparam != 0 => {
                    state.stop.store(true, Ordering::Relaxed);
                    DestroyWindow(hwnd);
                    return 0;
                }
                _ => {}
            }
        }
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

pub fn show_error(message: &str) {
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            wide(message).as_ptr(),
            wide("DataTrace").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn run() -> io::Result<()> {
    let _runtime = collector::initialize_runtime()?;
    let path = history::data_path()?;
    // Scope window discovery to this database, including isolated test instances.
    let key = path
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    let class = wide(&format!("DataTraceDesktopWindow-{key:016x}"));
    let background = std::env::args_os().any(|arg| arg == "--background");
    if std::env::args_os().any(|arg| arg == "--exit") {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        // The installer uses this to stop the existing tray instance before
        // removing its files. Wait for the process, including its SQLite handles.
        unsafe {
            let existing = FindWindowW(class.as_ptr(), ptr::null());
            if existing.is_null() {
                return Ok(());
            }
            let mut pid = 0;
            GetWindowThreadProcessId(existing, &mut pid);
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if process.is_null() {
                return Err(io::Error::last_os_error());
            }
            PostMessageW(existing, WM_COMMAND, crate::tray::EXIT, 0);
            let result = WaitForSingleObject(process, 10_000);
            CloseHandle(process);
            if result != WAIT_OBJECT_0 {
                return Err(io::Error::other(
                    "DataTrace did not exit; close it from its tray menu and retry",
                ));
            }
        }
        return Ok(());
    }
    // Prevent overlapping collectors writing to one history database.
    let _history_lock = match history::writer_lock(&path) {
        Ok(lock) => lock,
        Err(error) => {
            // Opening the shortcut again restores the running tray instance.
            let existing = unsafe { FindWindowW(class.as_ptr(), ptr::null()) };
            if existing.is_null() {
                return Err(error);
            }
            if !background {
                unsafe {
                    crate::tray::show(existing);
                }
            }
            return Ok(());
        }
    };
    // SAFETY: all UI handles and state stay on this thread for the entire message loop.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let instance = GetModuleHandleW(ptr::null());
        let window_class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hIcon: LoadIconW(instance, 1usize as *const u16),
            lpszClassName: class.as_ptr(),
            ..mem::zeroed()
        };
        if RegisterClassW(&window_class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let state = Box::new(RefCell::new(State::new()));
        let dpi = GetDpiForSystem().max(96) as i32;
        let width = (1040 * dpi / 96).min(GetSystemMetrics(SM_CXSCREEN) - 48);
        let height = (860 * dpi / 96).min(GetSystemMetrics(SM_CYSCREEN) - 48);
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.as_ptr(),
            wide(&format!("DataTrace {}", env!("CARGO_PKG_VERSION"))).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            (&*state as *const RefCell<State>).cast(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        // Hidden startup does not reliably deliver an initial WM_SIZE. Lay out
        // controls before any timer can populate the native list or combo boxes.
        state.borrow().layout(hwnd);
        let color = BG;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR as u32,
            &color as *const _ as *const _,
            4,
        );
        if !background || !state.borrow().tray_ready {
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
        }
        let mut message = MSG::default();
        loop {
            let result = GetMessageW(&mut message, ptr::null_mut(), 0, 0);
            if result == 0 {
                break;
            }
            if result < 0 {
                return Err(io::Error::last_os_error());
            }
            if IsDialogMessageW(hwnd, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        drop(state);
    }
    Ok(())
}
