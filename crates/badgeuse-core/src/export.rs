//! Exports : feuille d'un créneau, et récapitulatif d'une période avec statistiques.
//! Le format suit l'extension du fichier : `.csv` (pour Excel en français : `;`, UTF-8 avec BOM), sinon xlsx.

use crate::domain::{self, Tally};
use crate::model::*;
use crate::{Error, Result, db, sessions};
use chrono::{Datelike, NaiveDate, NaiveDateTime};
use rusqlite::Connection;
use rust_xlsxwriter::{
    Color, ConditionalFormatText, ConditionalFormatTextRule, Format, FormatAlign, FormatBorder, Table, TableColumn, TableStyle, Workbook,
    Worksheet,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::Path;

fn is_csv(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))
}

/// CSV lisible directement par Excel en français : séparateur `;`, UTF-8 avec BOM.
fn csv_writer(path: &Path) -> Result<csv::Writer<std::fs::File>> {
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"\xEF\xBB\xBF")?;
    Ok(csv::WriterBuilder::new().delimiter(b';').from_writer(f))
}

fn status_color(s: Option<Status>) -> Color {
    match s {
        Some(Status::Present) => Color::RGB(0xC6EFCE),
        Some(Status::Late) => Color::RGB(0xFFE699),
        Some(Status::Excused) => Color::RGB(0xBDD7EE),
        Some(Status::Absent) => Color::RGB(0xFFC7CE),
        None => Color::RGB(0xEDEDED),
    }
}

fn header_fmt() -> Format {
    Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0x305496))
        .set_font_color(Color::White)
        .set_border(FormatBorder::Thin)
        .set_text_wrap()
        .set_align(FormatAlign::VerticalCenter)
}

fn cell_fmt() -> Format {
    Format::new().set_border(FormatBorder::Thin)
}

fn status_fmt(s: Option<Status>) -> Format {
    cell_fmt().set_background_color(status_color(s)).set_align(FormatAlign::Center)
}

fn title_fmt() -> Format {
    Format::new().set_bold().set_font_size(14)
}

fn fmt_dt(d: NaiveDateTime) -> String {
    d.format("%d/%m/%Y %H:%M").to_string()
}

fn write_headers(ws: &mut Worksheet, row: u32, headers: &[&str], widths: &[f64]) -> Result<()> {
    let h = header_fmt();
    for (i, t) in headers.iter().enumerate() {
        ws.write_string_with_format(row, i as u16, *t, &h)?;
        if let Some(w) = widths.get(i) {
            ws.set_column_width(i as u16, *w)?;
        }
    }
    Ok(())
}

fn write_legend(ws: &mut Worksheet, row: u32) -> Result<()> {
    ws.write_string_with_format(row, 0, "Légende :", &Format::new().set_bold())?;
    let items = [
        (Some(Status::Present), "P = présent"),
        (Some(Status::Late), "R = en retard"),
        (Some(Status::Excused), "AJ = absence justifiée"),
        (Some(Status::Absent), "A = absent"),
        (None, "· = non renseigné"),
    ];
    for (i, (s, t)) in items.iter().enumerate() {
        ws.write_string_with_format(row, i as u16 + 1, *t, &status_fmt(*s))?;
    }
    Ok(())
}

const SESSION_HEADERS: [&str; 9] = ["Nom", "Prénom", "N° étudiant", "Groupe(s)", "Statut", "Heure", "Source", "Motif", "Attendu"];
/// Colonne « Statut » (colorée en xlsx).
const STATUS_COL: usize = 4;

fn session_cells(r: &AttendanceRow) -> [String; 9] {
    [
        r.student.last_name.to_uppercase(),
        r.student.first_name.clone(),
        r.student.student_number.clone(),
        r.groups.clone(),
        r.status.map(Status::label).unwrap_or("Non badgé").into(),
        r.scanned_at.map(|t| t.format("%H:%M:%S").to_string()).unwrap_or_default(),
        r.source.map(Source::label).unwrap_or("").into(),
        r.reason.clone().unwrap_or_default(),
        if r.expected { "Oui" } else { "Non" }.into(),
    ]
}

/// Feuille d'émargement d'un créneau (xlsx, ou CSV si `path` finit par `.csv`).
pub fn export_session(c: &Connection, session_id: Id, path: &Path) -> Result<()> {
    let d = sessions::detail(c, session_id)?;
    if is_csv(path) {
        return export_session_csv(&d, path);
    }
    let s = &d.session.session;
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("Émargement")?;

    ws.write_string_with_format(0, 0, &s.title, &title_fmt())?;
    ws.write_string(
        1,
        0,
        format!(
            "{} – {}{} · Retard après {} min",
            fmt_dt(s.starts_at),
            s.ends_at.format("%H:%M"),
            s.room.as_deref().map(|r| format!(" · Salle {r}")).unwrap_or_default(),
            s.late_after_min
        ),
    )?;
    ws.write_string(2, 0, format!("Groupes : {}", d.session.targets))?;
    let k = &d.session.counts;
    ws.write_string(
        3,
        0,
        format!(
            "Attendus : {} · Présents : {} · Retards : {} · Absents : {} · Justifiés : {}{}",
            k.expected,
            k.present,
            k.late,
            k.absent,
            k.excused,
            if s.state == SessionState::Closed { "" } else { " · (créneau non clos)" }
        ),
    )?;

    let hr = 5;
    write_headers(ws, hr, &SESSION_HEADERS, &[22.0, 18.0, 14.0, 14.0, 18.0, 8.0, 10.0, 30.0, 9.0])?;
    let cf = cell_fmt();
    for (i, r) in d.rows.iter().enumerate() {
        let row = hr + 1 + i as u32;
        for (j, v) in session_cells(r).iter().enumerate() {
            let f = if j == STATUS_COL { status_fmt(r.status) } else { cf.clone() };
            ws.write_string_with_format(row, j as u16, v, &f)?;
        }
    }
    let last = hr + d.rows.len() as u32;
    if !d.rows.is_empty() {
        ws.autofilter(hr, 0, last, 8)?;
    }
    ws.set_freeze_panes(hr + 1, 0)?;
    wb.save(path)?;
    Ok(())
}

/// CSV d'un créneau : une ligne par étudiant, précédée du titre et de la date du créneau.
fn export_session_csv(d: &SessionDetail, path: &Path) -> Result<()> {
    let s = &d.session.session;
    let mut w = csv_writer(path)?;
    w.write_record(["Créneau", "Début"].iter().chain(SESSION_HEADERS.iter()))?;
    let (title, start) = (s.title.as_str(), fmt_dt(s.starts_at));
    for r in &d.rows {
        let cells = session_cells(r);
        w.write_record([title, start.as_str()].into_iter().chain(cells.iter().map(String::as_str)))?;
    }
    w.flush()?;
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PeriodFilter {
    pub from: Option<NaiveDateTime>,
    pub to: Option<NaiveDateTime>,
    /// Vide + `cohort_ids` vide = tous les étudiants.
    #[serde(default)]
    pub group_ids: Vec<Id>,
    #[serde(default)]
    pub cohort_ids: Vec<Id>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportSummary {
    pub sessions: usize,
    pub students: usize,
}

#[derive(Clone)]
struct Col {
    session: Session,
    /// Étudiants concernés (attendus ou ayant une ligne de présence) → statut.
    cells: HashMap<Id, Option<Status>>,
    /// Heure du badge (ou de la saisie manuelle) des étudiants qui en ont une.
    times: HashMap<Id, NaiveDateTime>,
}

fn filter_students(c: &Connection, f: &PeriodFilter) -> Result<Option<HashSet<Id>>> {
    if f.group_ids.is_empty() && f.cohort_ids.is_empty() {
        return Ok(None);
    }
    let mut set = HashSet::new();
    let mut by_group = c.prepare("SELECT student_id FROM student_groups WHERE group_id = ?1")?;
    for g in &f.group_ids {
        for id in by_group.query_map([g], |r| r.get(0))? {
            set.insert(id?);
        }
    }
    let mut by_cohort = c.prepare("SELECT id FROM students WHERE cohort_id = ?1")?;
    for co in &f.cohort_ids {
        for id in by_cohort.query_map([co], |r| r.get(0))? {
            set.insert(id?);
        }
    }
    Ok(Some(set))
}

/// Données d'une période : créneaux (chronologiques) et étudiants concernés (triés par nom).
#[derive(Clone)]
struct Period {
    cols: Vec<Col>,
    students: Vec<(Student, String)>,
    /// Nom de chaque promotion (id → nom), pour découper le suivi par promotion.
    cohorts: HashMap<Id, String>,
}

impl Period {
    /// Bilan d'un étudiant. Créneau pas encore clos et étudiant non badgé : non compté.
    fn tally(&self, sid: Id) -> Tally {
        let mut t = Tally::default();
        for col in &self.cols {
            if let Some(st) = col.cells.get(&sid) {
                if st.is_none() && col.session.state != SessionState::Closed {
                    continue;
                }
                t.add(*st);
            }
        }
        t
    }
}

fn gather(c: &Connection, f: &PeriodFilter) -> Result<Period> {
    let wanted = filter_students(c, f)?;
    let mut list = sessions::list(c, f.from, f.to)?;
    list.reverse(); // ordre chronologique

    let mut cols: Vec<Col> = vec![];
    let mut students: BTreeMap<(String, String, Id), (Student, String)> = BTreeMap::new();
    for sr in list {
        let detail = sessions::detail(c, sr.session.id)?;
        let mut cells = HashMap::new();
        let mut times = HashMap::new();
        for r in detail.rows {
            if wanted.as_ref().is_some_and(|w| !w.contains(&r.student.id)) {
                continue;
            }
            cells.insert(r.student.id, r.status);
            if let Some(t) = r.scanned_at {
                times.insert(r.student.id, t);
            }
            students
                .entry((r.student.last_name.to_lowercase(), r.student.first_name.to_lowercase(), r.student.id))
                .or_insert((r.student, r.groups));
        }
        if !cells.is_empty() {
            cols.push(Col { session: sr.session, cells, times });
        }
    }
    let cohorts = c
        .prepare("SELECT id, name FROM cohorts")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<Id, String>>>()?;
    Ok(Period { cols, students: students.into_values().collect(), cohorts })
}

/// Récapitulatif sur une période (xlsx : matrice étudiants × créneaux + statistiques ;
/// CSV si `path` finit par `.csv` : matrice et bilan par étudiant, sans les statistiques par groupe).
pub fn export_period(c: &Connection, f: &PeriodFilter, path: &Path) -> Result<ExportSummary> {
    let data = gather(c, f)?;
    if is_csv(path) {
        export_period_csv(&data, path)?;
    } else {
        export_period_xlsx(&data, f, path)?;
    }
    Ok(ExportSummary { sessions: data.cols.len(), students: data.students.len() })
}

/// Suivi général (xlsx uniquement) : un onglet par promotion et par mois (`BACH1 SEPTEMBRE`…), une ligne par étudiant
/// (`NOM`, `PRENOM`) et deux colonnes par jour ouvré (`21-AM`, `21-PM`) contenant `P`, `R hh:mm` ou `ABS`.
/// Même mise en page que le classeur de suivi de l'école, pour copier-coller les onglets tels quels.
pub fn export_followup(c: &Connection, f: &PeriodFilter, path: &Path) -> Result<ExportSummary> {
    if is_csv(path) {
        return Err(Error::Invalid("Le suivi général s'exporte au format Excel (.xlsx).".into()));
    }
    let data = gather(c, f)?;
    if data.cols.is_empty() {
        return Err(Error::Invalid("Aucun créneau sur cette période.".into()));
    }
    export_followup_xlsx(&data, f, path)?;
    Ok(ExportSummary { sessions: data.cols.len(), students: data.students.len() })
}

/// Dernier jour du mois de `d`.
fn end_of_month(d: NaiveDate) -> NaiveDate {
    let (y, m) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
    NaiveDate::from_ymd_opt(y, m, 1).and_then(|n| n.pred_opt()).unwrap_or(d)
}

/// Nom d'onglet valide pour Excel : 31 caractères au plus, sans `[ ] : * ? / \\`, unique (sans tenir compte de la casse).
fn sheet_name(base: &str, used: &mut HashSet<String>) -> String {
    let clean: String = base.chars().map(|c| if "[]:*?/\\".contains(c) { '-' } else { c }).collect();
    let clean = clean.trim().trim_matches('\'').to_string();
    let mut n = 1;
    loop {
        let suffix = if n == 1 { String::new() } else { format!(" ({n})") };
        let keep = 31 - suffix.chars().count();
        let name: String = clean.chars().take(keep).collect::<String>() + &suffix;
        if used.insert(name.to_lowercase()) {
            return name;
        }
        n += 1;
    }
}

/// Étudiants du suivi par promotion : un lot par promotion (par ordre alphabétique ; « SANS PROMO » pour ceux qui
/// n'en ont pas, à la fin). Un seul lot sans nom si aucun étudiant n'a de promotion.
fn followup_parts(data: &Period) -> Vec<(Option<String>, Vec<&(Student, String)>)> {
    let mut by_cohort: BTreeMap<Option<(String, Id)>, Vec<&(Student, String)>> = BTreeMap::new();
    for st in &data.students {
        let key = st.0.cohort_id.map(|id| (data.cohorts.get(&id).cloned().unwrap_or_default(), id));
        by_cohort.entry(key).or_default().push(st);
    }
    if by_cohort.keys().all(Option::is_none) {
        return vec![(None, data.students.iter().collect())];
    }
    let (mut named, mut none) = (vec![], None);
    for (key, list) in by_cohort {
        match key {
            Some((name, _)) => named.push((Some(name), list)),
            None => none = Some((Some("SANS PROMO".to_string()), list)),
        }
    }
    named.extend(none);
    named
}

fn export_followup_xlsx(data: &Period, f: &PeriodFilter, path: &Path) -> Result<()> {
    let cols = &data.cols;
    let first = cols.first().map_or_else(|| db::now().date(), |c| c.session.starts_at.date());
    let last = cols.last().map_or(first, |c| c.session.starts_at.date());
    let start = f.from.map_or(first, |d| d.date().min(first));
    // Le dernier mois va jusqu'à sa fin, comme dans le classeur de suivi.
    let end = end_of_month(f.to.map_or(last, |d| d.date().max(last)));

    // Créneaux par (jour, après-midi ?) et week-ends à afficher.
    let mut by_half: HashMap<(NaiveDate, bool), Vec<&Col>> = HashMap::new();
    let mut weekend: BTreeSet<NaiveDate> = BTreeSet::new();
    for col in cols {
        let day = col.session.starts_at.date();
        if day.weekday().number_from_monday() > 5 {
            weekend.insert(day);
        }
        let (am, pm) = domain::half_days(col.session.starts_at, col.session.ends_at);
        if am {
            by_half.entry((day, false)).or_default().push(col);
        }
        if pm {
            by_half.entry((day, true)).or_default().push(col);
        }
    }
    let days = domain::followup_days(start, end, &weekend);
    let several_years = days.first().map(|d| d.year()) != days.last().map(|d| d.year());

    let mut wb = Workbook::new();
    let mut used = HashSet::new();
    let center = Format::new().set_align(FormatAlign::Center);
    let colored = |font: u32, fill: u32| Format::new().set_font_color(Color::RGB(font)).set_background_color(Color::RGB(fill));
    for (promo, students) in followup_parts(data) {
        for month in days.chunk_by(|a, b| (a.year(), a.month()) == (b.year(), b.month())) {
            let ws = wb.add_worksheet();
            let mut name = domain::month_name_fr(month[0].month()).to_string();
            if several_years {
                name = format!("{name} {}", month[0].year());
            }
            if let Some(p) = &promo {
                name = format!("{p} {name}");
            }
            ws.set_name(sheet_name(&name, &mut used))?;

            let mut heads = vec!["NOM".to_string(), "PRENOM".to_string()];
            for d in month {
                heads.extend(["AM", "PM"].map(|h| format!("{:02}-{h}", d.day())));
            }
            let last_col = (heads.len() - 1) as u16;
            let last_row = students.len() as u32;
            let columns: Vec<TableColumn> = heads.iter().map(|h| TableColumn::new().set_header(h)).collect();
            ws.add_table(0, 0, last_row, last_col, &Table::new().set_style(TableStyle::Light8).set_columns(&columns))?;

            for (i, (s, _)) in students.iter().enumerate() {
                let row = 1 + i as u32;
                ws.write_string(row, 0, s.last_name.to_uppercase())?;
                ws.write_string(row, 1, s.first_name.to_lowercase())?;
                for (j, d) in month.iter().enumerate() {
                    for (k, pm) in [false, true].into_iter().enumerate() {
                        let entries: Vec<(Option<Status>, Option<NaiveDateTime>)> = by_half
                            .get(&(*d, pm))
                            .into_iter()
                            .flatten()
                            .filter_map(|col| col.cells.get(&s.id).map(|st| (*st, col.times.get(&s.id).copied())))
                            .collect();
                        let text = domain::followup_cell(&entries);
                        if !text.is_empty() {
                            ws.write_string_with_format(row, 2 + (2 * j + k) as u16, text, &center)?;
                        }
                    }
                }
            }

            ws.set_column_width(0, 17.0)?;
            ws.set_column_width(1, 15.0)?;
            ws.set_column_range_width(2, last_col, 11.85)?;
            ws.set_freeze_panes(1, 2)?;
            // Mêmes couleurs que le classeur : ABS rouge, R orange, P vert (l'ordre fixe la priorité).
            for (text, font, fill) in [("ABS", 0x9C0006, 0xFFC7CE), ("R", 0x9C5700, 0xF8CBAD), ("P", 0x006100, 0xC6EFCE)] {
                let rule = ConditionalFormatText::new()
                    .set_rule(ConditionalFormatTextRule::Contains(text.into()))
                    .set_format(colored(font, fill));
                ws.add_conditional_format(1, 2, last_row, last_col, &rule)?;
            }
        }
    }
    wb.save(path)?;
    Ok(())
}

fn export_period_csv(data: &Period, path: &Path) -> Result<()> {
    let mut w = csv_writer(path)?;
    let mut head: Vec<String> = ["Nom", "Prénom"].map(String::from).to_vec();
    head.extend(data.cols.iter().map(|c| format!("{} {}", fmt_dt(c.session.starts_at), c.session.title)));
    head.extend(["Créneaux", "Présent", "Retard", "Abs. justifiée", "Abs. non justifiée", "Taux de présence (%)"].map(String::from));
    w.write_record(&head)?;
    for (s, _) in &data.students {
        let t = data.tally(s.id);
        let mut rec = vec![s.last_name.to_uppercase(), s.first_name.clone()];
        rec.extend(data.cols.iter().map(|c| match c.cells.get(&s.id) {
            Some(st) => st.map(Status::code).unwrap_or("·").to_string(),
            None => String::new(),
        }));
        rec.extend([t.sessions, t.present, t.late, t.excused, t.absent].map(|v| v.to_string()));
        rec.push(format!("{:.0}", t.attendance_rate() * 100.0));
        w.write_record(&rec)?;
    }
    w.flush()?;
    Ok(())
}

/// Lots de la période par promotion : un seul (sans nom) s'il y a au plus une promotion, sinon un lot par
/// promotion avec ses seuls étudiants et les créneaux où l'un d'eux figure.
fn period_parts(data: &Period) -> Vec<(Option<String>, Period)> {
    let parts = followup_parts(data);
    if parts.len() <= 1 {
        return vec![(None, Period { cols: data.cols.clone(), students: data.students.clone(), cohorts: data.cohorts.clone() })];
    }
    parts
        .into_iter()
        .map(|(promo, list)| {
            let ids: HashSet<Id> = list.iter().map(|(s, _)| s.id).collect();
            let cols = data
                .cols
                .iter()
                .filter_map(|c| {
                    let cells: HashMap<Id, Option<Status>> = c.cells.iter().filter(|(id, _)| ids.contains(id)).map(|(id, st)| (*id, *st)).collect();
                    let times = c.times.iter().filter(|(id, _)| ids.contains(id)).map(|(id, t)| (*id, *t)).collect();
                    (!cells.is_empty()).then(|| Col { session: c.session.clone(), cells, times })
                })
                .collect();
            let students = list.into_iter().cloned().collect();
            (promo, Period { cols, students, cohorts: data.cohorts.clone() })
        })
        .collect()
}

/// Excel : une feuille « Présences » et une « Statistiques » ; avec plusieurs promotions, deux feuilles par
/// promotion (`Promo 2027`, `Promo 2027 - Stats`).
fn export_period_xlsx(data: &Period, f: &PeriodFilter, path: &Path) -> Result<()> {
    let mut wb = Workbook::new();
    let mut used = HashSet::new();
    for (promo, part) in &period_parts(data) {
        let (matrix, stats) = match promo {
            Some(p) => (p.clone(), format!("{p} - Stats")),
            None => ("Présences".to_string(), "Statistiques".to_string()),
        };
        write_matrix(&mut wb, &sheet_name(&matrix, &mut used), part, f)?;
        write_stats(&mut wb, &sheet_name(&stats, &mut used), part)?;
    }
    wb.save(path)?;
    Ok(())
}

/// Feuille matrice : étudiants × créneaux.
fn write_matrix(wb: &mut Workbook, name: &str, data: &Period, f: &PeriodFilter) -> Result<()> {
    let (cols, students) = (&data.cols, &data.students);
    let tally_of = |sid: Id| data.tally(sid);
    let cf = cell_fmt();
    let pct = cf.clone().set_num_format("0%");

        let ws = wb.add_worksheet();
    ws.set_name(name)?;
        let period = match (f.from, f.to) {
            (Some(a), Some(b)) => format!("du {} au {}", a.format("%d/%m/%Y"), b.format("%d/%m/%Y")),
            (Some(a), None) => format!("depuis le {}", a.format("%d/%m/%Y")),
            (None, Some(b)) => format!("jusqu'au {}", b.format("%d/%m/%Y")),
            (None, None) => "toutes dates".into(),
        };
        ws.write_string_with_format(0, 0, format!("Présences {period}"), &title_fmt())?;
        ws.write_string(1, 0, format!("Généré le {}", fmt_dt(db::now())))?;
        let hr = 3;
        write_headers(ws, hr, &["Nom", "Prénom"], &[22.0, 18.0])?;
        let h = header_fmt().set_align(FormatAlign::Center);
        for (j, col) in cols.iter().enumerate() {
            let cidx = 2 + j as u16;
            ws.write_string_with_format(
                hr,
                cidx,
                format!("{}\n{}", col.session.starts_at.format("%d/%m %Hh%M"), col.session.title),
                &h,
            )?;
            ws.set_column_width(cidx, 11.0)?;
        }
        let rate_col = 2 + cols.len() as u16;
        ws.write_string_with_format(hr, rate_col, "Taux de présence", &h)?;
        ws.set_column_width(rate_col, 11.0)?;
        ws.set_row_height(hr, 45)?;

        for (i, (s, _)) in students.iter().enumerate() {
            let row = hr + 1 + i as u32;
            ws.write_string_with_format(row, 0, s.last_name.to_uppercase(), &cf)?;
            ws.write_string_with_format(row, 1, &s.first_name, &cf)?;
            for (j, col) in cols.iter().enumerate() {
                let cidx = 2 + j as u16;
                match col.cells.get(&s.id) {
                    Some(st) => ws.write_string_with_format(row, cidx, st.map(Status::code).unwrap_or("·"), &status_fmt(*st))?,
                    None => ws.write_string_with_format(row, cidx, "", &cf)?,
                };
            }
            ws.write_number_with_format(row, rate_col, tally_of(s.id).attendance_rate(), &pct)?;
        }
        ws.set_freeze_panes(hr + 1, 2)?;
        write_legend(ws, hr + 2 + students.len() as u32)?;
    Ok(())
}

/// Feuille statistiques : par étudiant, puis par groupe.
fn write_stats(wb: &mut Workbook, name: &str, data: &Period) -> Result<()> {
    let students = &data.students;
    let tally_of = |sid: Id| data.tally(sid);
    let cf = cell_fmt();
    let pct = cf.clone().set_num_format("0%");
        let ws = wb.add_worksheet();
    ws.set_name(name)?;
        ws.write_string_with_format(0, 0, "Par étudiant", &title_fmt())?;
        let heads = ["Nom", "Prénom", "Créneaux", "Présent", "Retard", "Abs. justifiée", "Abs. non justifiée", "Taux de présence"];
        write_headers(ws, 1, &heads, &[22.0, 18.0, 10.0, 10.0, 10.0, 12.0, 12.0, 12.0])?;
        let write_tally = |ws: &mut Worksheet, row: u32, col: u16, t: &Tally| -> Result<()> {
            for (k, v) in [t.sessions, t.present, t.late, t.excused, t.absent].iter().enumerate() {
                ws.write_number_with_format(row, col + k as u16, *v as f64, &cf)?;
            }
            ws.write_number_with_format(row, col + 5, t.attendance_rate(), &pct)?;
            Ok(())
        };

        let mut per_group: BTreeMap<String, (usize, Tally)> = BTreeMap::new();
        for (i, (s, groups)) in students.iter().enumerate() {
            let row = 2 + i as u32;
            let t = tally_of(s.id);
            ws.write_string_with_format(row, 0, s.last_name.to_uppercase(), &cf)?;
            ws.write_string_with_format(row, 1, &s.first_name, &cf)?;
            write_tally(ws, row, 2, &t)?;
            let names: Vec<&str> = if groups.is_empty() { vec!["(sans groupe)"] } else { groups.split(", ").collect() };
            for g in names {
                let e = per_group.entry(g.to_string()).or_default();
                e.0 += 1;
                e.1.merge(&t);
            }
        }

        let start = 4 + students.len() as u32;
        ws.write_string_with_format(start, 0, "Par groupe", &title_fmt())?;
        write_headers(
            ws,
            start + 1,
            &["Groupe", "Étudiants", "Créneaux × étudiants", "Présent", "Retard", "Abs. justifiée", "Abs. non justifiée", "Taux de présence"],
            &[],
        )?;
        for (i, (g, (n, t))) in per_group.iter().enumerate() {
            let row = start + 2 + i as u32;
            ws.write_string_with_format(row, 0, g, &cf)?;
            ws.write_number_with_format(row, 1, *n as f64, &cf)?;
            write_tally(ws, row, 2, t)?;
        }
        ws.set_freeze_panes(2, 0)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attendance::{self, tests::{dt, fixture}};
    use calamine::{Data, Reader};

    #[test]
    fn xlsx_roundtrip() {
        let (c, sid, _, [_, _, chloe]) = fixture();
        attendance::open(&c, sid).unwrap();
        attendance::record_scan(&c, sid, "04:A1", dt("2026-11-17 08:20")).unwrap();
        attendance::set_manual(&c, sid, chloe, Status::Present, Some("ajout")).unwrap();
        attendance::close(&c, sid).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let p1 = dir.path().join("creneau.xlsx");
        export_session(&c, sid, &p1).unwrap();
        let mut wb = calamine::open_workbook_auto(&p1).unwrap();
        let r = wb.worksheet_range("Émargement").unwrap();
        assert_eq!(r.get_value((0, 0)), Some(&Data::String("Réseaux".into())));
        // En-têtes ligne 6, puis Dupont (retard), Martin (absent), Petit (ajout manuel)
        assert_eq!(r.get_value((6, 4)), Some(&Data::String("En retard".into())));
        assert_eq!(r.get_value((7, 4)), Some(&Data::String("Absent".into())));
        assert_eq!(r.get_value((8, 6)), Some(&Data::String("Manuel".into())));

        let p2 = dir.path().join("periode.xlsx");
        let sum = export_period(&c, &PeriodFilter::default(), &p2).unwrap();
        assert_eq!((sum.sessions, sum.students), (1, 3));
        let mut wb = calamine::open_workbook_auto(&p2).unwrap();
        let m = wb.worksheet_range("Présences").unwrap();
        assert_eq!(m.get_value((4, 2)), Some(&Data::String("R".into())));
        assert_eq!(m.get_value((5, 2)), Some(&Data::String("A".into())));
        assert_eq!(m.get_value((4, 3)), Some(&Data::Float(1.0)));
        let st = wb.worksheet_range("Statistiques").unwrap();
        assert_eq!(st.get_value((3, 6)), Some(&Data::Float(1.0))); // Martin : 1 absence non justifiée
    }

    #[test]
    fn followup_workbook() {
        let (c, sid, _, [_, _, chloe]) = fixture();
        attendance::open(&c, sid).unwrap();
        attendance::record_scan(&c, sid, "04:A1", dt("2026-11-17 08:20")).unwrap(); // Alice : en retard
        attendance::set_manual(&c, sid, chloe, Status::Present, Some("ajout")).unwrap();
        attendance::close(&c, sid).unwrap(); // Bob : absent

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("suivi.xlsx");
        let f = PeriodFilter { from: Some(dt("2026-11-16 00:00")), ..Default::default() };
        let sum = export_followup(&c, &f, &p).unwrap();
        assert_eq!((sum.sessions, sum.students), (1, 3));

        let mut wb = calamine::open_workbook_auto(&p).unwrap();
        assert_eq!(wb.sheet_names(), vec!["BUT2 NOVEMBRE".to_string()]);
        let r = wb.worksheet_range("BUT2 NOVEMBRE").unwrap();
        // Du lundi 16 au lundi 30 novembre : 11 jours ouvrés × 2 + NOM, PRENOM.
        assert_eq!(r.width(), 2 + 11 * 2);
        assert_eq!(r.get_value((0, 0)), Some(&Data::String("NOM".into())));
        assert_eq!(r.get_value((0, 2)), Some(&Data::String("16-AM".into())));
        assert_eq!(r.get_value((0, 6)), Some(&Data::String("18-AM".into())));
        // Mardi 17 : créneau 8 h–10 h = matin seulement.
        assert_eq!(r.get_value((1, 0)), Some(&Data::String("DUPONT".into())));
        assert_eq!(r.get_value((1, 1)), Some(&Data::String("alice".into())));
        assert_eq!(r.get_value((1, 4)), Some(&Data::String("R 08:20".into())));
        assert_eq!(r.get_value((1, 5)), Some(&Data::Empty)); // après-midi : rien
        assert_eq!(r.get_value((2, 4)), Some(&Data::String("ABS".into())));
        assert_eq!(r.get_value((3, 4)), Some(&Data::String("P".into())));

        assert!(export_followup(&c, &f, &dir.path().join("x.csv")).is_err());
    }

    #[test]
    fn followup_one_sheet_per_promotion() {
        use crate::{groups, students};
        let (c, sid, _, _) = fixture();
        attendance::open(&c, sid).unwrap();
        attendance::close(&c, sid).unwrap();
        // Seconde promotion, avec un créneau l'après-midi du même jour.
        let program: Id = c.query_row("SELECT program_id FROM cohorts LIMIT 1", [], |r| r.get(0)).unwrap();
        let co2 = groups::create_cohort(&c, program, "BUT3", "2026-2027").unwrap().id;
        let zoe = students::create(&c, &students::tests::input("9", "Zola", "Zoé", Some(co2))).unwrap().id;
        students::link_card(&c, "04:Z9", zoe).unwrap();
        let s2 = sessions::create(
            &c,
            &SessionInput {
                title: "Maths".into(),
                room: None,
                starts_at: dt("2026-11-17 14:00"),
                ends_at: dt("2026-11-17 16:00"),
                late_after_min: 10,
                group_ids: vec![],
                cohort_ids: vec![co2],
            },
        )
        .unwrap()
        .id;
        attendance::open(&c, s2).unwrap();
        attendance::record_scan(&c, s2, "04:Z9", dt("2026-11-17 14:02")).unwrap();
        attendance::close(&c, s2).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("suivi.xlsx");
        let sum = export_followup(&c, &PeriodFilter::default(), &p).unwrap();
        assert_eq!((sum.sessions, sum.students), (2, 3)); // Alice, Bob (TD1) et Zoé
        let mut wb = calamine::open_workbook_auto(&p).unwrap();
        assert_eq!(wb.sheet_names(), vec!["BUT2 NOVEMBRE".to_string(), "BUT3 NOVEMBRE".to_string()]);
        let r = wb.worksheet_range("BUT3 NOVEMBRE").unwrap();
        assert_eq!(r.height(), 2); // en-tête + Zoé seulement
        assert_eq!(r.get_value((1, 0)), Some(&Data::String("ZOLA".into())));
        let pm = (0..r.width()).find(|&x| r.get_value((0, x as u32)) == Some(&Data::String("17-PM".into()))).unwrap();
        assert_eq!(r.get_value((1, pm as u32)), Some(&Data::String("P".into())));
        // Export Présences : deux feuilles par promotion, chacune avec ses seuls étudiants et créneaux.
        let pp = dir.path().join("presences.xlsx");
        export_period(&c, &PeriodFilter::default(), &pp).unwrap();
        let mut wb = calamine::open_workbook_auto(&pp).unwrap();
        assert_eq!(wb.sheet_names(), vec!["BUT2", "BUT2 - Stats", "BUT3", "BUT3 - Stats"]);
        let m = wb.worksheet_range("BUT3").unwrap();
        assert_eq!(m.get_value((3, 0)), Some(&Data::String("Nom".into())));
        assert_eq!(m.get_value((4, 0)), Some(&Data::String("ZOLA".into())));
        // Un seul créneau pour cette promotion : Nom, Prénom, créneau, puis directement le taux.
        assert_eq!(m.get_value((3, 3)), Some(&Data::String("Taux de présence".into())));
        let m2 = wb.worksheet_range("BUT2").unwrap();
        assert_eq!(m2.get_value((5, 0)), Some(&Data::String("MARTIN".into())));
        assert_eq!(wb.worksheet_range("BUT3 - Stats").unwrap().get_value((2, 0)), Some(&Data::String("ZOLA".into())));
        // Une seule promotion : ses onglets portent aussi son nom.
        let one = PeriodFilter { cohort_ids: vec![co2], ..Default::default() };
        export_followup(&c, &one, &p).unwrap();
        assert_eq!(calamine::open_workbook_auto(&p).unwrap().sheet_names(), vec!["BUT3 NOVEMBRE".to_string()]);
    }

    #[test]
    fn sheet_names_are_valid_and_unique() {
        let mut used = HashSet::new();
        assert_eq!(sheet_name("BACH1/Toulouse: SEPTEMBRE", &mut used), "BACH1-Toulouse- SEPTEMBRE");
        assert_eq!(sheet_name("bach1-toulouse- septembre", &mut used), "bach1-toulouse- septembre (2)");
        let long = sheet_name(&"X".repeat(40), &mut used);
        assert_eq!(long.chars().count(), 31);
    }

    #[test]
    fn csv_exports() {
        let (c, sid, _, _) = fixture();
        attendance::open(&c, sid).unwrap();
        attendance::record_scan(&c, sid, "04:A1", dt("2026-11-17 08:20")).unwrap();
        attendance::close(&c, sid).unwrap();
        let dir = tempfile::tempdir().unwrap();

        let p1 = dir.path().join("creneau.CSV");
        export_session(&c, sid, &p1).unwrap();
        let txt = std::fs::read_to_string(&p1).unwrap();
        assert!(txt.starts_with('\u{FEFF}'), "BOM UTF-8 pour Excel");
        let lines: Vec<&str> = txt.trim_start_matches('\u{FEFF}').lines().collect();
        assert_eq!(lines[0], "Créneau;Début;Nom;Prénom;N° étudiant;Groupe(s);Statut;Heure;Source;Motif;Attendu");
        assert_eq!(lines[1], "Réseaux;17/11/2026 08:00;DUPONT;Alice;1;TD1;En retard;08:20:00;Badge;;Oui");
        assert_eq!(lines[2], "Réseaux;17/11/2026 08:00;MARTIN;Bob;2;TD1;Absent;;Clôture;;Oui");

        let p2 = dir.path().join("periode.csv");
        let sum = export_period(&c, &PeriodFilter::default(), &p2).unwrap();
        assert_eq!((sum.sessions, sum.students), (1, 2));
        let txt = std::fs::read_to_string(&p2).unwrap();
        let lines: Vec<&str> = txt.trim_start_matches('\u{FEFF}').lines().collect();
        assert!(lines[0].ends_with(";17/11/2026 08:00 Réseaux;Créneaux;Présent;Retard;Abs. justifiée;Abs. non justifiée;Taux de présence (%)"));
        assert_eq!(lines[1], "DUPONT;Alice;R;1;0;1;0;0;100");
        assert_eq!(lines[2], "MARTIN;Bob;A;1;0;0;0;1;0");
    }
}
