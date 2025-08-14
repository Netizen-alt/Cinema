use chrono::Local;
use eframe::{
    egui,
    egui::{Align2, Color32, FontData, FontDefinitions, FontFamily, RichText, Vec2},
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/* ===================== Config ===================== */
const ROWS: usize = 8;   // A..H
const COLS: usize = 12;  // 1..12
const SAVE_FILE: &str = "seats.json";
const SHOWTIMES: [&str; 3] = ["13:00", "16:30", "20:00"];

fn seat_price(row_index: usize) -> i32 {
    if row_index <= 2 { 200 } else { 150 }
}

/* ================== Data Models =================== */
#[derive(Clone, Serialize, Deserialize)]
struct ShowState {
    // true = จองแล้ว, false = ว่าง
    seats: [[bool; COLS]; ROWS],
    sold_count: u32,
    revenue: i64,
}
impl Default for ShowState {
    fn default() -> Self {
        Self { seats: [[false; COLS]; ROWS], sold_count: 0, revenue: 0 }
    }
}

#[derive(Serialize, Deserialize)]
struct AllShows {
    map: std::collections::BTreeMap<String, ShowState>,
}
impl Default for AllShows {
    fn default() -> Self {
        let mut map = std::collections::BTreeMap::new();
        for t in SHOWTIMES {
            map.insert(t.to_string(), ShowState::default());
        }
        Self { map }
    }
}

/* ================= MessageBox State =============== */
#[derive(Clone, Copy, PartialEq, Eq)]
enum MsgBoxKind { Info, Confirm }

struct MessageBox {
    title: String,
    message: String,
    kind: MsgBoxKind,
    // เก็บงานที่รอ confirm (ถ้าเป็น Confirm)
    pending: Option<PendingAction>,
}

enum PendingAction {
    CancelSeats { ids: Vec<(usize, usize)> },
}

/* ====================== App ======================= */
struct App {
    shows: AllShows,
    current_time: String,
    pending_select: Vec<(usize, usize)>,
    cancel_input: String,
    // แทน toast ด้วย msgbox
    msgbox: Option<MessageBox>,
}

impl App {
    fn new() -> Self {
        let shows = if Path::new(SAVE_FILE).exists() {
            fs::read_to_string(SAVE_FILE).ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        } else {
            AllShows::default()
        };
        Self {
            shows,
            current_time: SHOWTIMES[0].to_string(),
            pending_select: Vec::new(),
            cancel_input: String::new(),
            msgbox: None,
        }
    }

    /* --------------- MessageBox helpers ------------- */
    fn show_info(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.msgbox = Some(MessageBox {
            title: title.into(),
            message: message.into(),
            kind: MsgBoxKind::Info,
            pending: None,
        });
    }

    fn show_confirm_cancel(&mut self, ids: Vec<(usize, usize)>) {
        if ids.is_empty() {
            self.show_info("ข้อผิดพลาด", "ไม่ได้ระบุที่นั่ง");
            return;
        }
        let list = ids.iter().map(|&(r,c)| seat_label(r,c)).collect::<Vec<_>>().join(", ");
        let msg = format!("ต้องการยกเลิกที่นั่งต่อไปนี้หรือไม่?\n{}", list);
        self.msgbox = Some(MessageBox {
            title: "ยืนยันการยกเลิก".to_string(),
            message: msg,
            kind: MsgBoxKind::Confirm,
            pending: Some(PendingAction::CancelSeats { ids }),
        });
    }

    /* ----------------- Persistence ------------------ */
    fn save(&mut self) {
        match serde_json::to_string_pretty(&self.shows)
            .ok().and_then(|s| fs::write(SAVE_FILE, s).ok())
        {
            Some(_) => self.show_info("บันทึกสถานะ", format!("บันทึกเรียบร้อย → {}", SAVE_FILE)),
            None => self.show_info("บันทึกสถานะ", "บันทึกล้มเหลว"),
        }
    }

    fn load(&mut self) {
        match fs::read_to_string(SAVE_FILE)
            .ok().and_then(|s| serde_json::from_str::<AllShows>(&s).ok())
        {
            Some(data) => { self.shows = data; self.show_info("โหลดสถานะ", "โหลดสำเร็จ"); }
            None => self.show_info("โหลดสถานะ", "โหลดล้มเหลว หรือไม่พบไฟล์"),
        }
    }

    /* ----------------- Accessors -------------------- */
    fn current_show_mut(&mut self) -> &mut ShowState {
        self.shows.map.entry(self.current_time.clone()).or_insert_with(ShowState::default)
    }
    // คืนค่าเป็น owned เพื่อเลี่ยงอ้างอิงชั่วคราว
    fn current_show(&self) -> ShowState {
        self.shows.map.get(&self.current_time).cloned().unwrap_or_default()
    }

    /* ---------------- Business logic ---------------- */
    fn toggle_seat(&mut self, r: usize, c: usize) {
        let was_booked = self.shows.map.get(&self.current_time).map(|s| s.seats[r][c]).unwrap_or(false);

        if !was_booked {
            // จอง
            {
                let s = self.current_show_mut();
                s.seats[r][c] = true;
                s.sold_count += 1;
                s.revenue += seat_price(r) as i64;
            }
            self.pending_select.push((r, c));
            self.show_info("จองสำเร็จ", format!("จอง {} (+{}฿)", seat_label(r, c), seat_price(r)));
        } else {
            // ยกเลิก
            {
                let s = self.current_show_mut();
                s.seats[r][c] = false;
                s.sold_count = s.sold_count.saturating_sub(1);
                s.revenue -= seat_price(r) as i64;
            }
            self.pending_select.retain(|&(rr, cc)| !(rr == r && cc == c));
            self.show_info("ยกเลิกสำเร็จ", format!("ยกเลิก {} (คืน {}฿)", seat_label(r, c), seat_price(r)));
        }
    }

    fn request_cancel_by_text(&mut self) {
        let ids = parse_seat_list(&self.cancel_input);
        if ids.is_empty() {
            self.show_info("ข้อผิดพลาด", "ไม่ได้ระบุที่นั่ง");
            return;
        }
        self.show_confirm_cancel(ids);
        self.cancel_input.clear();
    }

    fn perform_cancel(&mut self, ids: &[(usize, usize)]) {
        let mut refund = 0i64;
        let mut ok_any = false;
        {
            let s = self.current_show_mut();
            for &(r, c) in ids {
                if r < ROWS && c < COLS && s.seats[r][c] {
                    s.seats[r][c] = false;
                    s.sold_count = s.sold_count.saturating_sub(1);
                    refund += seat_price(r) as i64;
                    ok_any = true;
                }
            }
            if ok_any {
                s.revenue -= refund;
            }
        }
        if ok_any {
            for &(r, c) in ids {
                self.pending_select.retain(|&(rr, cc)| !(rr == r && cc == c));
            }
            self.show_info("ยกเลิกสำเร็จ", format!("คืนเงิน {}฿", refund));
        } else {
            self.show_info("ยกเลิกไม่สำเร็จ", "ไม่พบที่นั่งที่ถูกจองตามที่ระบุ");
        }
    }

    fn summary(&self) -> String {
        let mut sold_total = 0u32;
        let mut revenue_total = 0i64;
        for (_t, st) in &self.shows.map {
            sold_total += st.sold_count;
            revenue_total += st.revenue;
        }
        format!("รวมขายทั้งหมด {} ที่นั่ง | {} ฿", sold_total, revenue_total)
    }

    fn print_receipt_for_pending(&mut self) {
        if self.pending_select.is_empty() {
            self.show_info("พิมพ์ใบเสร็จ", "ยังไม่มีที่นั่งที่เลือกเพื่อพิมพ์ใบเสร็จ");
            return;
        }
        let time = &self.current_time;
        let ts = Local::now().format("%Y%m%d-%H%M%S").to_string();
        let dir = Path::new("receipts");
        let _ = fs::create_dir_all(dir);
        let path = dir.join(format!("receipt-{}.txt", ts));

        let mut total = 0i64;
        let mut lines = vec![
            format!("Receipt - รอบ {}", time),
            "---------------------------------".into(),
        ];
        let mut seats_txt = Vec::new();
        for &(r, c) in &self.pending_select {
            let price = seat_price(r) as i64;
            total += price;
            seats_txt.push(seat_label(r, c));
            lines.push(format!("{:<4}  {:>5} ฿", seat_label(r, c), price));
        }
        lines.push("---------------------------------".into());
        lines.push(format!("รวมทั้งสิ้น {:>5} ฿", total));
        lines.push(format!("ที่นั่ง: {}", seats_txt.join(", ")));
        lines.push(format!("เวลา: {}", Local::now().format("%Y-%m-%d %H:%M:%S")));

        if fs::write(&path, lines.join("\n")).is_ok() {
            self.pending_select.clear();
            self.show_info("พิมพ์ใบเสร็จ", format!("พิมพ์แล้ว → {}", path.display()));
        } else {
            self.show_info("พิมพ์ใบเสร็จ", "ไม่สำเร็จ");
        }
    }

    /* ------------------- UI Parts ------------------- */
    fn draw_topbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("🎬 ระบบจองตั๋วหนัง (Rust GUI)");
            ui.separator();

            egui::ComboBox::from_label("รอบฉาย")
                .selected_text(&self.current_time)
                .show_ui(ui, |ui| {
                    for t in SHOWTIMES {
                        ui.selectable_value(&mut self.current_time, t.to_string(), t);
                    }
                });

            if ui.button("บันทึกสถานะ").clicked() { self.save(); }
            if ui.button("โหลดสถานะ").clicked() { self.load(); }
            if ui.button("สรุปยอดขาย").clicked() {
                let text = self.summary();
                self.show_info("สรุปยอดขาย", text);
            }
            if ui.button("พิมพ์ใบเสร็จจากที่เลือก").clicked() {
                self.print_receipt_for_pending();
            }
        });
    }

    fn draw_modal(&mut self, ctx: &egui::Context) {
        if self.msgbox.is_none() { return; }

        // วาดฉากหลังโปร่งดำ
    egui::Area::new(egui::Id::new("modal_bg"))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha(160));
        });


        // กล่องข้อความ
        let mut close_now = false;
        let mut accept_now: Option<PendingAction> = None;

        egui::Window::new("")
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .resizable(false)
            .collapsible(false)
            .default_size(Vec2::new(420.0, 10.0))
            .show(ctx, |ui| {
                let mb = self.msgbox.as_ref().unwrap();
                ui.vertical_centered(|ui| {
                    ui.heading(&mb.title);
                    ui.add_space(8.0);
                    for line in mb.message.lines() {
                        ui.label(line);
                    }
                    ui.add_space(12.0);
                    ui.horizontal_centered(|ui| {
                        match mb.kind {
                            MsgBoxKind::Info => {
                                if ui.button("ตกลง").clicked() {
                                    close_now = true;
                                }
                            }
                            MsgBoxKind::Confirm => {
                                if ui.button("ยกเลิก").clicked() {
                                    close_now = true;
                                }
                                if ui.button("ตกลง").clicked() {
                                    if let Some(p) = &mb.pending {
                                        accept_now = Some(match p {
                                            PendingAction::CancelSeats { ids } =>
                                                PendingAction::CancelSeats { ids: ids.clone() },
                                        });
                                    }
                                    close_now = true;
                                }
                            }
                        }
                    });
                });
            });

        if close_now {
            // ทำ action ถ้ากดตกลงของ Confirm
            if let Some(action) = accept_now {
                match action {
                    PendingAction::CancelSeats { ids } => self.perform_cancel(&ids),
                }
            }
            self.msgbox = None;
        }
    }
}

/* =================== Utils ======================== */
fn seat_label(r: usize, c: usize) -> String {
    let ch = (b'A' + (r as u8)) as char;
    format!("{}{}", ch, c + 1)
}

fn parse_seat_list(s: &str) -> Vec<(usize, usize)> {
    s.split_whitespace()
        .filter_map(|tok| {
            let mut chars = tok.chars();
            let first = chars.next()?;
            let row = first.to_ascii_uppercase();
            if !('A'..='H').contains(&row) { return None; }
            let num_str: String = chars.collect();
            if num_str.is_empty() { return None; }
            let col_num = num_str.parse::<usize>().ok()?;
            if col_num == 0 || col_num > COLS { return None; }
            let r_idx = (row as u8 - b'A') as usize;
            let c_idx = col_num - 1;
            Some((r_idx, c_idx))
        })
        .collect()
}

/* ================== eframe::App =================== */
impl eframe::App for App {
    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        let _ = fs::write(SAVE_FILE, serde_json::to_string_pretty(&self.shows).unwrap());
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| self.draw_topbar(ui));

        egui::SidePanel::left("left").resizable(false).default_width(230.0).show(ctx, |ui| {
            ui.heading("เมนู");
            ui.separator();
            ui.label("สี: ว่าง = เทา, จองแล้ว = เขียว");

            ui.add_space(8.0);
            ui.label("ยกเลิกแบบพิมพ์ (A1 A2 B7):");
            ui.text_edit_singleline(&mut self.cancel_input);
            if ui.button("ยืนยันยกเลิก").clicked() {
                self.request_cancel_by_text(); // ← เปิด Confirm MessageBox
            }

            ui.add_space(12.0);
            ui.heading("สรุปรอบปัจจุบัน");
            let s = self.current_show();
            ui.label(format!("ขายแล้ว: {} ที่นั่ง", s.sold_count));
            ui.label(format!("รายได้: {} ฿", s.revenue));

            ui.add_space(12.0);
            ui.heading("สรุปรวมทุกเวลา");
            let mut sold_total = 0u32;
            let mut revenue_total = 0i64;
            for (_t, st) in &self.shows.map {
                sold_total += st.sold_count;
                revenue_total += st.revenue;
            }
            ui.label(format!("รวมขาย: {} ที่นั่ง", sold_total));
            ui.label(format!("รวมรายได้: {} ฿", revenue_total));
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(RichText::new(format!("ผังที่นั่ง รอบ {}", self.current_time)).strong());
                ui.add_space(12.0);
                if ui.button("ล้างการเลือกชั่วคราว").clicked() {
                    self.pending_select.clear();
                }
            });

            ui.separator();
            ui.add_space(4.0);

            let s = self.current_show();
            let cell_w = 34.0;
            let cell_h = 28.0;

            egui::Grid::new("seat_grid").spacing([6.0, 6.0]).show(ui, |ui| {
                ui.label("");
                for c in 1..=COLS {
                    ui.label(RichText::new(format!("{:>2}", c)).monospace());
                }
                ui.end_row();

                for r in 0..ROWS {
                    let row_label = ((b'A' + r as u8) as char).to_string();
                    ui.label(RichText::new(row_label).monospace().strong());
                    for c in 0..COLS {
                        let booked = s.seats[r][c];
                        let mut btn = egui::Button::new(
                            RichText::new(if booked { "X" } else { "O" }).monospace()
                        ).min_size(egui::vec2(cell_w, cell_h));

                        let fill = if booked { Color32::from_rgb(100, 200, 120) } else { Color32::from_gray(70) };
                        let stroke = if booked { Color32::from_gray(20) } else { Color32::from_gray(140) };
                        btn = btn.fill(fill).stroke(egui::Stroke::new(1.0, stroke));

                        if ui.add(btn).clicked() {
                            self.toggle_seat(r, c);
                        }
                    }
                    ui.label(RichText::new(format!("แถว {} ราคา {}฿", (b'A' + r as u8) as char, seat_price(r))).monospace());
                    ui.end_row();
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("บันทึกทันที").clicked() { self.save(); }
                if ui.button("โหลดจากไฟล์").clicked() { self.load(); }
            });
        });

        // วาด MessageBox ด้านบนสุด
        self.draw_modal(ctx);
    }
}

/* ===================== main ======================= */
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();

    eframe::run_native(
        "ForgeKit",
        options,
        Box::new(|cc| {
            // โหลดฟอนต์ไทย
            let mut fonts = FontDefinitions::default();
            fonts.font_data.insert(
                "sarabun".to_owned(),
                FontData::from_static(include_bytes!("../fonts/THSarabunNew.ttf")),
            );
            fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "sarabun".to_owned());
            fonts.families.get_mut(&FontFamily::Monospace).unwrap().push("sarabun".to_owned());
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(App::new()))
        }),
    )
}
