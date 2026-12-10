//! Commandes appelées depuis le front (`src/lib/api.ts`). Rester fin : déléguer à `badgeuse-core`.
//! Côté JS, les noms d'arguments sont en camelCase (`programId`), les champs des structs en snake_case.

use crate::AppState;
use badgeuse_core::attendance::{self, ScanOutcome};
use badgeuse_core::export::{self, ExportSummary, PeriodFilter};
use badgeuse_core::groups::{self, Kind};
use badgeuse_core::import::{self, ColumnMapping, ImportReport, Preview};
use badgeuse_core::model::*;
use badgeuse_core::nfc::{self, ReadersStatus};
use badgeuse_core::settings::{self, Settings};
use badgeuse_core::update::{self, UpdateOffer};
use badgeuse_core::{Error, Result, db, sessions, students};
use chrono::NaiveDateTime;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager, State};

type S<'a> = State<'a, AppState>;

// ---------- Groupes ----------

#[tauri::command]
pub fn tree(state: S) -> Result<Vec<ProgramNode>> {
    groups::tree(&state.db())
}

#[tauri::command]
pub fn create_program(state: S, name: String) -> Result<Program> {
    groups::create_program(&state.db(), &name)
}

#[tauri::command]
pub fn create_cohort(state: S, program_id: Id, name: String, school_year: String) -> Result<Cohort> {
    groups::create_cohort(&state.db(), program_id, &name, &school_year)
}

#[tauri::command]
pub fn create_group(state: S, cohort_id: Id, name: String) -> Result<Group> {
    groups::create_group(&state.db(), cohort_id, &name)
}

#[tauri::command]
pub fn rename_node(state: S, kind: Kind, id: Id, name: String) -> Result<()> {
    groups::rename(&state.db(), kind, id, &name)
}

#[tauri::command]
pub fn set_school_year(state: S, cohort_id: Id, school_year: String) -> Result<()> {
    groups::set_school_year(&state.db(), cohort_id, &school_year)
}

#[tauri::command]
pub fn delete_node(state: S, kind: Kind, id: Id) -> Result<()> {
    groups::delete(&state.db(), kind, id)
}

// ---------- Étudiants ----------

#[tauri::command]
pub fn list_students(state: S, filter: StudentFilter) -> Result<Vec<StudentRow>> {
    students::list(&state.db(), &filter)
}

#[tauri::command]
pub fn create_student(state: S, input: StudentInput, group_ids: Vec<Id>) -> Result<Student> {
    let c = state.db();
    let s = students::create(&c, &input)?;
    students::set_groups(&c, s.id, &group_ids)?;
    Ok(s)
}

#[tauri::command]
pub fn update_student(state: S, id: Id, input: StudentInput, group_ids: Vec<Id>) -> Result<Student> {
    let c = state.db();
    let s = students::update(&c, id, &input)?;
    students::set_groups(&c, id, &group_ids)?;
    Ok(s)
}

#[tauri::command]
pub fn delete_student(state: S, id: Id) -> Result<()> {
    students::delete(&state.db(), id)
}

#[tauri::command]
pub fn bulk_students(state: S, ids: Vec<Id>, action: BulkAction) -> Result<usize> {
    students::bulk(&state.db(), &ids, &action)
}

#[tauri::command]
pub fn link_card(state: S, uid: String, student_id: Id) -> Result<()> {
    let uid = nfc::parse_uid(&uid).map(|u| nfc::format_uid(&u)).ok_or_else(|| Error::Invalid("UID invalide".into()))?;
    students::link_card(&state.db(), &uid, student_id)
}

#[tauri::command]
pub fn unlink_card(state: S, uid: String) -> Result<()> {
    students::unlink_card(&state.db(), &uid)
}

// ---------- Import ----------

#[tauri::command]
pub fn import_preview(path: PathBuf) -> Result<Preview> {
    import::preview(&path)
}

#[tauri::command]
pub fn import_run(state: S, path: PathBuf, mapping: ColumnMapping, cohort_id: Id) -> Result<ImportReport> {
    let table = import::read_table(&path)?;
    import::import_students(&state.db(), &table, &mapping, cohort_id)
}

// ---------- Créneaux ----------

#[tauri::command]
pub fn list_sessions(state: S, from: Option<NaiveDateTime>, to: Option<NaiveDateTime>) -> Result<Vec<SessionRow>> {
    sessions::list(&state.db(), from, to)
}

#[tauri::command]
pub fn session_detail(state: S, id: Id) -> Result<SessionDetail> {
    sessions::detail(&state.db(), id)
}

#[tauri::command]
pub fn create_session(state: S, input: SessionInput) -> Result<Session> {
    sessions::create(&state.db(), &input)
}

#[tauri::command]
pub fn update_session(state: S, id: Id, input: SessionInput) -> Result<Session> {
    sessions::update(&state.db(), id, &input)
}

#[tauri::command]
pub fn duplicate_session(state: S, id: Id, starts_at: NaiveDateTime) -> Result<Session> {
    sessions::duplicate(&state.db(), id, starts_at)
}

#[tauri::command]
pub fn delete_session(state: S, id: Id) -> Result<()> {
    if state.active() == Some(id) {
        state.set_active(None);
    }
    sessions::delete(&state.db(), id)
}

#[tauri::command]
pub fn preview_session_series(starts_at: NaiveDateTime, rule: Recurrence) -> Result<SeriesPlan> {
    sessions::preview_series(starts_at, &rule)
}

#[tauri::command]
pub fn create_session_series(state: S, input: SessionInput, rule: Recurrence) -> Result<Vec<Session>> {
    sessions::create_series(&state.db(), &input, &rule)
}

#[tauri::command]
pub fn update_session_scoped(state: S, id: Id, input: SessionInput, scope: SeriesScope) -> Result<Session> {
    sessions::update_scoped(&state.db(), id, &input, scope)
}

/// Supprime un créneau (et selon `scope` les autres prévus de sa série) ; renvoie le nombre supprimé.
#[tauri::command]
pub fn delete_session_scoped(state: S, id: Id, scope: SeriesScope) -> Result<usize> {
    let ids = sessions::delete_scoped(&state.db(), id, scope)?;
    if state.active().is_some_and(|a| ids.contains(&a)) {
        state.set_active(None);
    }
    Ok(ids.len())
}

/// Ouvre le créneau et en fait le créneau actif (celui qui reçoit les badges).
#[tauri::command]
pub fn open_session(state: S, id: Id) -> Result<()> {
    attendance::open(&state.db(), id)?;
    state.set_active(Some(id));
    Ok(())
}

/// Clôt le créneau ; renvoie le nombre d'absents ajoutés automatiquement.
#[tauri::command]
pub fn close_session(state: S, id: Id) -> Result<usize> {
    let n = attendance::close(&state.db(), id)?;
    if state.active() == Some(id) {
        state.set_active(None);
    }
    Ok(n)
}

#[tauri::command]
pub fn reopen_session(state: S, id: Id) -> Result<()> {
    attendance::reopen(&state.db(), id)?;
    state.set_active(Some(id));
    Ok(())
}

#[tauri::command]
pub fn get_active_session(state: S) -> Option<Id> {
    state.active()
}

#[tauri::command]
pub fn set_active_session(state: S, id: Option<Id>) {
    state.set_active(id);
}

#[tauri::command]
pub fn set_attendance(state: S, session_id: Id, student_id: Id, status: Status, reason: Option<String>) -> Result<()> {
    attendance::set_manual(&state.db(), session_id, student_id, status, reason.as_deref())
}

#[tauri::command]
pub fn clear_attendance(state: S, session_id: Id, student_id: Id) -> Result<()> {
    attendance::clear(&state.db(), session_id, student_id)
}

#[tauri::command]
pub fn accept_unexpected(state: S, session_id: Id, student_id: Id) -> Result<Status> {
    attendance::accept_unexpected(&state.db(), session_id, student_id, db::now())
}

/// Rejoue un UID (après association d'une carte inconnue) ; le résultat arrive aussi en événement.
#[tauri::command]
pub fn rescan(app: AppHandle, state: S, uid: String) -> Result<ScanOutcome> {
    let focus = state.active();
    let outcome = attendance::scan(&state.db(), focus, &uid, db::now())?;
    let _ = tauri::Emitter::emit(&app, "card-scanned", &outcome);
    Ok(outcome)
}

// ---------- Export ----------

#[tauri::command]
pub fn export_session(state: S, session_id: Id, path: PathBuf) -> Result<()> {
    export::export_session(&state.db(), session_id, &path)
}

#[tauri::command]
pub fn export_period(state: S, filter: PeriodFilter, path: PathBuf) -> Result<ExportSummary> {
    export::export_period(&state.db(), &filter, &path)
}

#[tauri::command]
pub fn export_followup(state: S, filter: PeriodFilter, path: PathBuf) -> Result<ExportSummary> {
    export::export_followup(&state.db(), &filter, &path)
}

// ---------- Lecteur ----------

#[tauri::command]
pub fn reader_status(state: S) -> ReadersStatus {
    state.readers_status()
}

/// Simule la pose d'une carte (lecteur simulé uniquement).
#[tauri::command]
pub fn inject_card(state: S, uid: String) -> Result<()> {
    let mock = state.mock.as_ref().ok_or_else(|| Error::Invalid("Le lecteur simulé n'est pas actif".into()))?;
    let bytes = nfc::parse_uid(&uid).ok_or_else(|| Error::Invalid("UID invalide (ex. 04:24:A5:82)".into()))?;
    mock.inject(bytes);
    Ok(())
}

/// Active/désactive le mode « Test cartes » (badges diagnostiqués, pas enregistrés).
#[tauri::command]
pub fn set_card_test(state: S, enabled: bool) {
    state.card_test.store(enabled, Ordering::Relaxed);
}

// ---------- Réglages & données ----------

#[tauri::command]
pub fn get_settings(state: S) -> Result<Settings> {
    settings::load(&state.db())
}

#[tauri::command]
pub fn save_settings(state: S, settings: Settings) -> Result<()> {
    settings.reader.parse::<nfc::ReaderKind>().map_err(Error::Invalid)?;
    settings::save(&state.db(), &settings)?;
    state.feedback.store(settings.reader_feedback, Ordering::Relaxed);
    state.beep.store(settings.reader_beep.as_u8(), Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn backup_db(state: S, path: PathBuf) -> Result<()> {
    db::backup_to(&state.db(), &path)
}

#[tauri::command]
pub fn restore_db(state: S, path: PathBuf) -> Result<()> {
    let mut c = state.db();
    db::restore_from(&mut c, &path)?;
    let active = sessions::current_open(&c)?;
    drop(c);
    state.set_active(active);
    Ok(())
}

/// Adresse IP de ce PC sur le réseau local (à saisir sur la borne). Un socket UDP « connecté »
/// sert uniquement à lire l'interface choisie par le routage : aucun paquet n'est envoyé.
#[tauri::command]
pub fn local_address() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:9").ok()?; // adresse de documentation (RFC 5737), jamais routée
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

#[tauri::command]
pub fn data_path(state: S) -> String {
    state.db_path.display().to_string()
}

// ---------- Mise à jour des bornes ----------

/// Où l'appli range le paquet de borne qu'elle distribue (à côté de la base).
pub fn update_package_path(state: &AppState) -> PathBuf {
    state.db_path.parent().map(PathBuf::from).unwrap_or_default().join("kiosk-update").join("badgeuse-kiosk.deb")
}

#[derive(serde::Serialize)]
pub struct UpdateInfo {
    /// Clé publique à copier dans `update_public_key` de la configuration des bornes.
    pub public_key: Option<String>,
    /// Mise à jour actuellement proposée aux bornes.
    pub offer: Option<UpdateOffer>,
    /// Version du paquet de borne embarqué dans cette appli (par la CI) ; `None` en développement.
    pub bundled: Option<String>,
}

/// Paquet de borne embarqué dans l'appli : `(version, chemin)`. La CI le dépose dans `src-tauri/resources/kiosk/`.
fn bundled_package(app: &AppHandle) -> Option<(String, PathBuf)> {
    let dir = app.path().resource_dir().ok()?.join("kiosk");
    let names: Vec<String> = std::fs::read_dir(&dir).ok()?.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
    let (version, name) = update::newest_package(names.iter().map(String::as_str))?;
    Some((version, dir.join(name)))
}

fn update_info_of(app: &AppHandle, state: &AppState) -> Result<UpdateInfo> {
    let c = state.db();
    Ok(UpdateInfo {
        public_key: update::public_key(&c)?,
        offer: update::published(&c)?,
        bundled: bundled_package(app).map(|(v, _)| v),
    })
}

#[tauri::command]
pub fn update_info(app: AppHandle, state: S) -> Result<UpdateInfo> {
    update_info_of(&app, &state)
}

/// Crée la paire de clés de signature. `regenerate` : en refait une (les bornes devront recevoir la nouvelle
/// clé publique, et la mise à jour publiée est retirée).
#[tauri::command]
pub fn update_generate_keys(app: AppHandle, state: S, regenerate: bool) -> Result<UpdateInfo> {
    {
        let c = state.db();
        update::ensure_keys(&c, regenerate)?;
        if regenerate {
            let _ = std::fs::remove_file(update_package_path(&state));
        }
    }
    update_info_of(&app, &state)
}

/// Signe un paquet `badgeuse-kiosk_<version>_arm64.deb`, le range à côté de la base et le propose aux bornes.
fn publish_file(state: &AppState, path: &std::path::Path) -> Result<()> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let version = update::version_from_deb_name(name)
        .ok_or_else(|| Error::Invalid("Nom de fichier attendu : badgeuse-kiosk_<version>_arm64.deb".into()))?;
    let size = std::fs::metadata(&path).map_err(|e| Error::Invalid(format!("{} : {e}", path.display())))?.len();
    if size == 0 || size > update::MAX_PACKAGE_BYTES {
        return Err(Error::Invalid("Paquet vide ou trop volumineux".into()));
    }
    let data = std::fs::read(&path).map_err(|e| Error::Invalid(format!("{} : {e}", path.display())))?;
    // Le fichier `.deb` commence par la signature d'archive « ar » : évite de distribuer un fichier quelconque.
    if !data.starts_with(b"!<arch>\n") {
        return Err(Error::Invalid("Ce fichier n'est pas un paquet .deb".into()));
    }
    let dest = update_package_path(&state);
    let dir = dest.parent().unwrap_or(std::path::Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| Error::Invalid(format!("{} : {e}", dir.display())))?;
    let tmp = dest.with_extension("deb.tmp");
    std::fs::write(&tmp, &data).and_then(|()| std::fs::rename(&tmp, &dest)).map_err(|e| Error::Invalid(format!("{} : {e}", dest.display())))?;
    if let Err(e) = update::publish(&state.db(), &version, &data) {
        let _ = std::fs::remove_file(&dest);
        return Err(e);
    }
    Ok(())
}

/// Publie un paquet choisi à la main (paquet plus récent que l'appli, ou appli de développement).
#[tauri::command]
pub fn update_publish(app: AppHandle, state: S, path: PathBuf) -> Result<UpdateInfo> {
    publish_file(&state, &path)?;
    update_info_of(&app, &state)
}

/// « Mettre à jour les bornes » : propose aux bornes le paquet embarqué dans l'appli, en un clic.
/// Crée la clé de signature au besoin ; ne remplace jamais une version proposée plus récente.
#[tauri::command]
pub fn update_publish_bundled(app: AppHandle, state: S) -> Result<UpdateInfo> {
    let (version, path) = bundled_package(&app)
        .ok_or_else(|| Error::Invalid("Aucun paquet de borne dans cette version de l'appli (version de développement ?)".into()))?;
    let current = update::published(&state.db())?;
    match current {
        Some(o) if o.version == version => {}
        Some(o) if update::is_newer(&o.version, &version) => {
            return Err(Error::Invalid(format!(
                "La version {} est déjà proposée aux bornes, plus récente que celle de l'appli ({version})",
                o.version
            )));
        }
        _ => publish_file(&state, &path)?,
    }
    update_info_of(&app, &state)
}

/// Retire la mise à jour proposée : les bornes ne la téléchargent plus.
#[tauri::command]
pub fn update_unpublish(app: AppHandle, state: S) -> Result<UpdateInfo> {
    update::unpublish(&state.db())?;
    let _ = std::fs::remove_file(update_package_path(&state));
    update_info_of(&app, &state)
}
