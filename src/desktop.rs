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
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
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
const MUTED: u32 = rgb(0x68725F);
const BORDER: u32 = rgb(0xE4E7DA);
const OLIVE: u32 = rgb(0x587529);
const GREEN: u32 = rgb(0x71951E);
const GOLD: u32 = rgb(0xF4BE38);
const LIGHT_GOLD: u32 = rgb(0xEDDA5E);
const PAUSE: i32 = 100;
const REFRESH: i32 = 101;
const RESET: i32 = 102;
const ADAPTER: i32 = 103;
const TABLE: i32 = 104;
const PERIOD: i32 = 105;
const DELETE_HISTORY: i32 = 106;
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
        Result<attribution_windows::Report, String>,
        Option<String>,
    ),
    History(Option<u64>, u32, Result<Summary, String>),
    Deleted(Result<(), String>),
}

#[derive(Clone)]
struct Selection {
    manual: Option<u64>,
    hours: u32,
    paused: bool,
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
            report: None,
            combo_ids: vec![None],
            combo_signature: Vec::new(),
            updated: "Waiting for a sample".into(),
            hours: 24,
            selection: Arc::new(Mutex::new(Selection {
                manual: None,
                hours: 24,
                paused: false,
            })),
            clear_history: Arc::new(AtomicBool::new(false)),
            summary: None,
            history_error: None,
            report_cached: false,
            report_hours: 24,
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
            (29, 600),
            (32, 500),
            (12, 400),
            (18, 600),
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
                TOTAL_RX | TOTAL_TX | TOTAL_ALL => 3,
                240 | 241 => 5,
                201 | 202 | 203 | 204 | 205 | 206 | 207 | 208 | 209 | 225 | 226 | 227 | 228
                | 229 | QUALITY | APP_STATUS | APP_PERIOD | DETAIL | FOOTER | CHART_MAX => 4,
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
            (201, "Network activity, on your device.", 0),
            (202, "USAGE WINDOW", 4),
            (203, "Downloaded", 0),
            (204, "Uploaded", 0),
            (205, "Total usage", 0),
            (TOTAL_RX, "—", 3),
            (TOTAL_TX, "—", 3),
            (TOTAL_ALL, "—", 3),
            (RATE_RX, "Waiting for a sample", 4),
            (RATE_TX, "Waiting for a sample", 4),
            (225, "Recorded intervals · last 24 hours", 4),
            (240, "Live traffic", 5),
            (206, "Download", 4),
            (207, "Upload", 4),
            (208, "Recent measured intervals · gaps left blank", 4),
            (CHART_MAX, "Waiting for samples", 4),
            (QUALITY, "Waiting for a connection…", 4),
            (241, "Application usage", 5),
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
            "&Refresh apps",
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
            DELETE_HISTORY,
            "BUTTON",
            "&Delete history",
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
        for (index, title) in [
            "Application / bucket",
            "Downloaded",
            "Uploaded",
            "Name source",
        ]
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
                        .map(|row| (row.guid.clone(), row.name.clone()));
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
                        Err(format!("History unavailable: {error}")),
                    ));
                }
                let key = (
                    choice.hours,
                    choice.manual,
                    selected_adapter.as_ref().map(|row| row.0.clone()),
                );
                if !persistence_failed
                    && (last_key.as_ref() != Some(&key)
                        || last_summary.elapsed() >= Duration::from_secs(10))
                {
                    let summary = match database.as_mut() {
                        Ok(db) => {
                            let adapter = match selected_adapter {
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
                        .send(Event::History(choice.manual, choice.hours, summary))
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
        let compact = (780 - h).clamp(0, 60);
        let shift = compact + compact.min(20);
        self.place(200, 62, 21, 270, 42);
        self.place(201, 63, 65, 350, 22);
        self.place(PILL, w - 411, 32, 145, 25);
        self.place(PAUSE, w - 253, 26, 91, 38);
        self.place(REFRESH, w - 150, 26, 126, 38);
        self.place(202, 25, 104, 110, 20);
        self.place(PERIOD, 145, 96, 190, 240);
        self.place(ADAPTER, w - 440, 96, 280, 240);
        self.place(RESET, w - 147, 94, 123, 32);
        let cw = (w - 72) / 3;
        for (offset, title, total, sub) in [
            (0, 203, TOTAL_RX, RATE_RX),
            (1, 204, TOTAL_TX, RATE_TX),
            (2, 205, TOTAL_ALL, 225),
        ] {
            let x = 24 + offset * (cw + 12);
            self.place(title, x + 20, 151, cw - 36, 22);
            self.place(total, x + 18, 177, cw - 34, 46);
            self.place(sub, x + 20, 226, cw - 35, 19);
        }
        self.place(240, 44, 286, 145, 27);
        self.place(206, 220, 292, 88, 20);
        self.place(207, 322, 292, 75, 20);
        self.place(CHART_MAX, w - 230, 292, 184, 20);
        self.place(208, 44, 428 - compact, 350, 20);
        self.place(QUALITY, 25, 466 - compact, w - 50, 22);
        self.place(241, 25, 508 - shift, 250, 27);
        self.place(APP_STATUS, 25, 539 - shift, w - 50, 21);
        self.place(APP_PERIOD, 25, 564 - shift, w - 50, 20);
        self.place(TABLE, 24, 594 - shift, w - 48, h - 674 + shift);
        self.place(DETAIL, 25, h - 69, w - 50, 22);
        self.place(FOOTER, 25, h - 35, w - 190, 22);
        self.place(DELETE_HISTORY, w - 150, h - 40, 126, 28);
        let widths = [w - 530, 140, 140, 170];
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
    unsafe fn refresh_apps(&mut self) {
        if self.app_busy {
            return;
        }
        self.app_busy = true;
        self.text(REFRESH, "Refreshing…");
        EnableWindow(self.controls[&REFRESH], 0);
        self.text(
            APP_STATUS,
            if self.report.is_some() {
                "Refreshing Windows history · showing the previous result"
            } else {
                "Reading Windows history · this can take a few seconds"
            },
        );
        let tx = self.tx.clone();
        let hours = self.hours.max(1);
        // Session measurements have no historical app equivalent; retain an
        // explicitly labelled 24-hour Windows report for that view.
        let hours = if self.hours == 0 { 24 } else { hours };
        thread::spawn(move || {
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
            let _ = tx.send(Event::Apps(hours, result, note));
        });
    }
    unsafe fn update_combo(&mut self) {
        let signature = self
            .model
            .adapters
            .iter()
            .map(|row| (row.id, row.name.clone(), row.up))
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
                row.name,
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
        self.text(QUALITY, &self.model.quality);
        self.text(
            225,
            if session {
                "Valid samples · this session only"
            } else {
                "Saved intervals · selected window"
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
                        row.name.as_str()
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
                    let start = attribution_windows::unix_millis_utc(first).unwrap_or_else(|_|"unknown".into());
                    format!("Saved for {} · coverage starts {} UTC · gaps excluded",summary.adapter_name,start.get(..19).unwrap_or(&start).replace('T'," "))
                }
                None => "No recorded intervals in this window yet · keep DataTrace open to collect history".into(),
            }
        } else {
            "Local history · recording while this app is open".into()
        };
        self.text(FOOTER, &footer);
        self.text(
            CHART_MAX,
            &crate::ui_presentation::chart_scale(self.model.history.iter().copied()),
        );
    }
    unsafe fn show_apps(&mut self) {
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
                "{}{} OS-attributed records · {} · {} h window · may be delayed",
                if self.report_cached {
                    "Saved result · "
                } else {
                    ""
                },
                report.records.len(),
                report.profile_name,
                self.report_hours,
            ),
        );
        self.text(
            APP_PERIOD,
            &format!(
                "Window (UTC): {}  →  {}",
                report
                    .start_utc
                    .get(..19)
                    .unwrap_or(&report.start_utc)
                    .replace('T', " "),
                report
                    .end_utc
                    .get(..19)
                    .unwrap_or(&report.end_utc)
                    .replace('T', " ")
            ),
        );
        let sums = report.records.iter().fold((0u128, 0u128), |(rx, tx), row| {
            (rx + row.received as u128, tx + row.sent as u128)
        });
        let residual = match report.aggregate.as_ref() {
            Ok((rx, tx)) => {
                let value = (*rx as i128 + *tx as i128) - (sums.0 as i128 + sums.1 as i128);
                format!(
                    "OS aggregate difference: {}{} · select a row for its Windows identity",
                    if value < 0 { "−" } else { "" },
                    bytes(value.unsigned_abs())
                )
            }
            Err(_) => {
                "OS aggregate comparison unavailable · select a row for its Windows identity".into()
            }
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
                Event::History(manual, hours, result) => {
                    if manual != self.model.manual || hours != self.hours {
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
                Event::Apps(hours, result, note) => {
                    self.app_busy = false;
                    self.text(REFRESH, "&Refresh apps");
                    EnableWindow(self.controls[&REFRESH], 1);
                    let requested = if self.hours == 0 { 24 } else { self.hours };
                    if hours != requested {
                        self.refresh_apps();
                        continue;
                    }
                    match result {
                        Ok(report) => {
                            self.report = Some(report);
                            self.report_hours = hours;
                            self.report_cached = note
                                .as_ref()
                                .is_some_and(|note| note.starts_with("Saved Windows result"));
                            self.show_apps();
                            if let Some(note) = note {
                                self.text(DETAIL, &note);
                            }
                        }
                        Err(error) => {
                            if self.report.is_some() {
                                self.text(APP_STATUS,"Refresh failed · showing previous Windows records · Refresh apps to retry");
                                // Preserve the previous result's displayed UTC window.
                                self.text(DETAIL, &error);
                            } else {
                                self.text(
                                    APP_STATUS,
                                    "Windows app usage unavailable · use Refresh apps to retry",
                                );
                                self.text(APP_PERIOD, &error);
                                self.text(
                                    DETAIL,
                                    "No app figures are inferred from adapter traffic.",
                                );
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
        let compact = (780 - h).clamp(0, 60);
        let card = (w - 72) / 3;
        for i in 0..3 {
            let x = 24 + i * (card + 12);
            rounded(
                dc,
                RECT {
                    left: p(x),
                    top: p(136),
                    right: p(x + card),
                    bottom: p(258),
                },
                WHITE,
                BORDER,
                p(15),
            );
        }
        rounded(
            dc,
            RECT {
                left: p(24),
                top: p(274),
                right: p(w - 24),
                bottom: p(455 - compact),
            },
            WHITE,
            BORDER,
            p(15),
        );
        rounded(
            dc,
            RECT {
                left: p(25),
                top: p(32),
                right: p(49),
                bottom: p(56),
            },
            OLIVE,
            OLIVE,
            p(7),
        );
        line(
            dc,
            &[
                POINT { x: p(29), y: p(47) },
                POINT { x: p(34), y: p(47) },
                POINT { x: p(37), y: p(39) },
                POINT { x: p(41), y: p(45) },
                POINT { x: p(46), y: p(39) },
            ],
            LIGHT_GOLD,
            p(2).max(1),
        );
        fill(
            dc,
            &RECT {
                left: p(206),
                top: p(297),
                right: p(214),
                bottom: p(305),
            },
            GREEN,
        );
        fill(
            dc,
            &RECT {
                left: p(309),
                top: p(297),
                right: p(317),
                bottom: p(305),
            },
            GOLD,
        );
        for y in [334, 374 - compact / 2, 414 - compact] {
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
            .map(|point| point.0.max(point.1))
            .fold(1.0_f64, f64::max);
        for (channel, color) in [(0, GREEN), (1, GOLD)] {
            let mut segment = Vec::new();
            let offset = 60usize.saturating_sub(state.model.history.len());
            for (index, point) in state.model.history.iter().enumerate() {
                if let Some(point) = point {
                    let value = if channel == 0 { point.0 } else { point.1 };
                    segment.push(POINT {
                        x: p(44 + ((offset + index) as i32 * (w - 88)) / 59),
                        y: p(414 - compact - (value / max * (78 - compact) as f64) as i32),
                    });
                } else {
                    line(dc, &segment, color, p(2).max(1));
                    segment.clear();
                }
            }
            line(dc, &segment, color, p(2).max(1));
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
        if selected {
            GREEN
        } else {
            OLIVE
        }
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
                RATE_RX | RATE_TX | PILL => OLIVE,
                _ => MUTED,
            },
        );
        let on_card = matches!(
            id,
            203 | 204
                | 205
                | 206
                | 207
                | 208
                | 225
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
            y: 720 * dpi / 96,
        };
        return 0;
    }
    if message == WM_ERASEBKGND {
        return 1;
    }
    if message == WM_DESTROY {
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
        let cell = &*holder;
        if message == WM_PAINT {
            let state = cell.try_borrow().ok();
            paint(hwnd, state.as_deref());
            return 0;
        }
        if let Ok(mut state) = cell.try_borrow_mut() {
            match message {
                WM_CREATE => {
                    if let Err(error) = state.init(hwnd) {
                        show_error(&error.to_string());
                        return -1;
                    }
                    return 0;
                }
                WM_SIZE => {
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
                    return 0;
                }
                WM_COMMAND => {
                    let id = (wparam & 0xffff) as i32;
                    let code = (wparam >> 16) as u32;
                    match id {
                        PAUSE => {
                            state.model.pause();
                            if let Ok(mut selection) = state.selection.lock() {
                                selection.paused = state.model.paused;
                            }
                            state.update_metrics();
                        }
                        RESET => {
                            state.model.reset();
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
                                state.summary = None;
                                if let Ok(mut selection) = state.selection.lock() {
                                    selection.hours = *hours;
                                }
                                state.update_metrics();
                                state.refresh_apps();
                            }
                        }
                        REFRESH => state.refresh_apps(),
                        ADAPTER if code == CBN_SELCHANGE => {
                            let index =
                                SendMessageW(state.controls[&ADAPTER], CB_GETCURSEL, 0, 0) as usize;
                            if let Some(id) = state.combo_ids.get(index).copied() {
                                state.model.select(id);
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
    // Prevent overlapping collectors writing to one history database.
    let _history_lock = history::writer_lock(&history::data_path()?)?;
    // SAFETY: all UI handles and state stay on this thread for the entire message loop.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let instance = GetModuleHandleW(ptr::null());
        let class = wide("DataTraceDesktopWindow");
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
            wide("DataTrace").as_ptr(),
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
        let color = BG;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR as u32,
            &color as *const _ as *const _,
            4,
        );
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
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
