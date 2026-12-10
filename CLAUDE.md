# Badgeuse

Application de bureau Linux pour faire l'appel des étudiants avec leur carte étudiant NFC.
Elle gère les créneaux d'émargement, les groupes (cursus > promotion > groupe) et l'export Excel / CSV des présences.
Utilisateur cible : un enseignant, sur son PC, avec un lecteur ACS ACR122U.

## Stack

- **Tauri 2** : backend Rust dans `src-tauri/`, interface Svelte 5 + TypeScript + Vite dans `src/`.
- **Logique métier** : crate `crates/badgeuse-core`, indépendante de Tauri.
  - Base : SQLite via `rusqlite` (bundled).
  - Excel : `rust_xlsxwriter` pour l'export, `calamine` + `csv` pour l'import.
  - NFC : `pcsc` (feature `pcsc`) et `rusb` (feature `usb`, libusb vendored).
- **Base** : `~/.local/share/fr.badgeuse.app/badgeuse.db`.

## Commandes

```bash
npm install                                   # une fois
npm run tauri dev                             # lance l'appli (vrai lecteur, détection auto)
BADGEUSE_READER=mock npm run tauri dev        # lecteur simulé : champ « Badger » sur l'écran d'émargement
cargo test -p badgeuse-core                   # tests métier (pas besoin de webkit ni pcsclite)
npm run check                                 # svelte-check (types TS + Svelte)
npm test                                      # vitest (src/**/*.test.ts)
TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/badgeuse-updater.key)" TAURI_SIGNING_PRIVATE_KEY_PASSWORD= \
  npm run tauri build                         # .deb + AppImage (+ .sig de mise à jour) dans target/release/bundle/
python3 tools/acr122u_test.py 30              # diagnostic du lecteur en USB direct (sans pcscd)
python3 tools/carte_tool.py                   # testeur PC/SC : lecteur + UID/ATR + contenu de la carte
python3 tools/carte_tool.py read 4            # lit un bloc/une page
python3 tools/carte_tool.py write 6 DEADBEEF  # écrit (édite) une carte MIFARE Classic / Ultralight / NTAG
cargo test -p badgeuse-kiosk                  # borne Raspberry Pi : file d'attente, envoi, affichage
cargo deb -p badgeuse-kiosk                   # paquet .deb de la borne (arm64 sur un Pi / runner arm64)
sudo apt install ./badgeuse-kiosk_X.Y.Z_arm64.deb  # sur le Pi : apt (pas dpkg -i) pour récupérer cage + chromium
```

Prérequis système (Ubuntu/Debian) :
`sudo apt install libwebkit2gtk-4.1-dev libpcsclite-dev pcscd libccid pcsc-tools`.
Le pilote noyau `pn533_usb` capture l'ACR122U : il faut le blacklister pour PC/SC
(`/etc/modprobe.d/blacklist-acr122u.conf` → `blacklist pn533_usb`). Le backend USB direct le détache lui-même.

## CI/CD et versions

- `.github/workflows/release.yml` : à chaque push sur `main`, calcule la version (`tools/next_version.sh`), compile la borne
  (`badgeuse-kiosk_X.Y.Z_arm64.deb`, runner arm64) et l'appli (`.deb` + AppImage, Ubuntu 22.04), crée le tag `vX.Y.Z` et la release
  GitHub. `[skip release]` dans le message du commit : rien n'est publié.
- Seul ce qui a changé depuis le dernier tag est compilé (`tools/what_changed.sh`) : rien (docs, outils, fixtures) → pas de release ;
  borne inchangée → pas de job `kiosk`, l'appli embarque le `.deb` de la dernière release qui en contient un ; borne ou
  `crates/` changés → borne + appli (la borne est embarquée dans l'appli).
- Version = dernier tag + type des commits depuis ce tag : `[breaking]` → majeure (mineure tant qu'on est en 0.x), `[feat]` → mineure,
  tout le reste → correctif. Sans tag : 0.1.0. La version n'est **jamais commitée** : la CI l'inscrit avant de compiler
  (`tools/set_version.sh`), les `0.1.0` des `Cargo.toml`/`package.json`/`tauri.conf.json` ne sont donc que des valeurs de dev.
- Mise à jour de l'appli (plugin updater) : la CI signe `.deb` et AppImage avec le secret `TAURI_SIGNING_PRIVATE_KEY`
  (clé publique dans `tauri.conf.json` → `plugins.updater`) et publie `latest.json` dans la release (`linux-x86_64-deb`,
  `linux-x86_64-appimage`). Changer de clé = les appli déjà installées refusent les mises à jour suivantes.
- Le job `app` attend `kiosk` : le `.deb` de la borne est embarqué dans l'appli (aucun téléchargement à l'exécution, le dépôt est privé).
- Le paquet de la borne est construit sans révision Debian (`--deb-revision ""`) : le nom du fichier est celui lu par l'appli pour
  « Publier un paquet ». `kiosk.yml` et `app.yml` : tests sur `dev` et les pull requests.

## Architecture

```
crates/badgeuse-core/src/
  model.rs       types sérialisés vers le front (miroir : src/lib/types.ts)
  domain.rs      règles pures : statut présent/retard, comptage, taux, dates d'une série, jours fériés
  db.rs          ouverture, migrations (PRAGMA user_version), sauvegarde/restauration
  groups.rs students.rs sessions.rs attendance.rs settings.rs   accès données par entité
  import.rs      CSV (UTF-8/Windows-1252, ; , tab) et XLSX/XLS/ODS → étudiants
  export.rs      xlsx ou CSV (selon l'extension ; CSV = « ; » + BOM UTF-8) : feuille d'un créneau, et période
                 (matrice + statistiques ; le CSV n'a pas les statistiques par groupe)
  nfc/           trait CardReader, run_loop (reconnexion, anti-rebond 3 s), pcsc.rs, usb.rs, mock.rs, acr122.rs,
                 diagnostic.rs (type de carte d'après ATR/SAK, pour « Test cartes »)
  update.rs      mise à jour des bornes : SHA-256, signature Ed25519, comparaison de versions, clés/offre en base
  remote.rs      protocole borne ↔ appli (RemoteScan, RemoteReply, HeartbeatReply) et règles pures : correction
                 d'horloge, jeton (comparaison en temps constant), réponse minimale pour l'écran de la borne
crates/badgeuse-kiosk/   borne de scan (Raspberry Pi) : binaire séparé, sans Tauri
  config.rs      /etc/badgeuse-kiosk.toml (validé : HTTP seulement, jeton obligatoire, affichage en 127.0.0.1)
  queue.rs       file SQLite des badges non transmis (écrits AVANT l'envoi, supprimés une fois traités)
  updater.rs     mise à jour : la borne dépose un paquet vérifié ; `--apply-update` (service root) le revérifie et lance dpkg
  client.rs      client HTTP (trait Transport, doublé dans les tests) ; kiosk.rs : on_card + flush (toutes les 10 s)
  display.rs web.rs static/index.html   page plein écran servie sur 127.0.0.1:8080 (interrogation de /state, aucune ressource distante)
  readers.rs     lecteurs PC/SC (un thread par lecteur) ou simulé ; dist/ : unités systemd, polkit, scripts du .deb
                 postinst : coupe le bureau (lightdm…, cible multi-user, rétabli par postrm), active borne + affichage si le
                 jeton est renseigné ; dist/cursor : curseur invisible (thème « default » privé via XCURSOR_PATH : cage ignore XCURSOR_THEME) ; Chromium en --password-store=basic (pas de trousseau) ; profil Chromium dans /run/badgeuse-display
src-tauri/src/
  lib.rs         état (Mutex<Connection>, créneau affiché = préféré), un thread par lecteur + superviseur PC/SC → événements
  commands.rs    #[tauri::command] fins qui délèguent au core
  app_update.rs  mise à jour de l'appli : vérification au démarrage + chaque jour (événement `app-update`), installation puis redémarrage
  remote_server.rs  serveur HTTP (axum) des bornes : POST /api/scan et /api/heartbeat, jeton Bearer, → card-scanned
src/
  lib/api.ts     wrappers typés des commandes et des événements
  lib/app.svelte.ts   route (#/page/id), statut lecteur, créneau actif, toasts, dialogues natifs
  lib/sessionTags.ts  repères A, B, C… des créneaux ouverts (ordre début puis id, comme `sessions::open_rows`) ; couleurs `.tag-N` (app.css)
  lib/calendar.ts     placement des créneaux dans la vue semaine (pistes en cas de chevauchement)
  pages/         Accueil (« Aujourd'hui »), Emargement (écran live + projection ; une carte par créneau ouvert quand il y en a plusieurs), Affichage (plein écran : créneau actif jusqu'à début + retard, puis « prochain émargement à … »), Creneaux (agenda semaine / liste), Etudiants, Groupes (même entrée de menu, onglets), Exports, Cartes (test), Reglages
  components/    Icon (SVG locaux), Modal, TargetPicker, StudentPicker, Projection, SessionForm, StudentForm, ImportWizard…
```

Flux d'un badge :
1. Le thread `nfc-reader` détecte la carte.
2. `on_card` (lib.rs) appelle `attendance::scan` : le badge va au créneau **ouvert** où l'étudiant est attendu
   (`domain::pick_scan_session`, voir « Plusieurs créneaux ouverts ») ; aucun créneau ouvert → `identify`.
3. L'événement `card-scanned` (un `ScanOutcome`, avec `session_id` pour un badge enregistré / déjà compté) part vers le
   front, avec le retour LED/bip.
4. Une carte inconnue ouvre `StudentPicker`, puis `link_card` puis `rescan`.

Mode « Test cartes » (`set_card_test`, actif tant que la page `#/cartes` est affichée) : `on_card` émet
`card-test` (un `CardDiagnostic`) au lieu d'enregistrer quoi que ce soit, même si un créneau est actif.

Flux d'un badge de **borne** (réglage `remote_enabled`, désactivé par défaut ; activation et port pris en compte au démarrage) :
1. La borne écrit le badge dans sa file locale, puis l'envoie (`POST /api/scan`, `RemoteScan` avec `scan_id` unique).
2. `remote_server.rs` vérifie le jeton, puis `attendance::record_remote_scan` : même scan_id = même réponse (table `remote_scans`,
   purgée à 30 jours) ; heure corrigée de l'écart d'horloge de la borne (le Pi n'a pas de pile) ; créneau choisi comme pour
   un badge local, avec en plus les créneaux **clos** depuis dont la fenêtre contient l'heure du badge. Un badge rejoué
   après la clôture remplace l'absence `auto`.
3. L'événement `card-scanned` part vers le front comme pour un badge local ; la borne reçoit une `RemoteReply` minimale
   (avec `session` : repère, intitulé, salle, horaires du créneau qui a reçu le badge). Le signal de vie renvoie tous les
   créneaux ouverts (`HeartbeatReply.sessions`, repérés A, B…) et le prochain prévu aujourd'hui (`next`) ;
   `session_title` / `progress` (premier créneau) restent pour les bornes plus anciennes.
4. Hors ligne, la borne garde le badge et le renvoie dans l'ordre (toutes les 10 s) avec son heure d'origine.
   En mode « Test cartes », un badge rejoué (`RemoteScan::is_replay`) est refusé en 503 pour que la borne le garde.
   Une borne apparaît dans `ReadersStatus` (`backend: "remote"`, nom `borne:<device>`), hors ligne après 30 s sans signal.

**Mise à jour des bornes** (Réglages → Mise à jour des bornes) : en un clic, « Mettre à jour les bornes » publie le
`badgeuse-kiosk_<version>_arm64.deb` embarqué dans l'appli (ressource `kiosk/`, déposée par la CI dans `src-tauri/resources/kiosk/` ;
vide en dev, où « Avancé → Publier un autre paquet… » reste possible). Jamais de remplacement d'une offre plus récente. L'appli le range dans `<données>/kiosk-update/`, le signe (Ed25519, clé privée en base, jamais envoyée) et l'annonce dans la réponse au
signal de vie (`HeartbeatReply.update`) ; la borne le télécharge (`GET /api/update/package`, jeton) si elle est au repos (file vide,
aucun badge depuis 60 s), contrôle signature + empreinte avec `update_public_key` (config de la borne, vide = désactivé) et le dépose
dans `/var/lib/badgeuse-kiosk/update/`. `badgeuse-kiosk-update.path` déclenche alors `badgeuse-kiosk-update.service` (root) :
`--apply-update` revérifie tout, copie dans `/run/badgeuse-kiosk-update` (0700) puis `dpkg -i --force-confold`. Jamais de version
plus ancienne ; le jeton seul ne permet pas de pousser un paquet (il circule en clair sur le LAN).

## Vocabulaire et règles métier

| UI (fr) | Code (en) |
|---|---|
| cursus | program |
| promotion | cohort |
| groupe TD/TP | group |
| créneau | session |
| présence | attendance |
| absence justifiée | excused |

- Attendus d'un créneau = étudiants **actifs** des groupes ciblés ∪ des promotions ciblées (`sessions::EXPECTED_SQL`).
- Statut au badge :
  - `present` si l'heure ≤ début + `late_after_min` (borne incluse), sinon `late` ;
  - un nouveau badge ne rétrograde jamais un présent/retard, mais remplace une absence.
- Clôture : les attendus sans ligne passent `absent` avec `source='auto'`. La réouverture supprime ces lignes `auto`.
- Automatique (réglages `auto_open`, `auto_open_lead_min`, `auto_close`) : un thread `sessions-auto` (lib.rs) appelle
  `attendance::run_auto` toutes les 20 s (règle pure : `domain::auto_action`). Un créneau `planned` s'ouvre de
  `début − avance` jusqu'à sa fin (jamais après coup). À chaque passage, le créneau actif est réévalué (`domain::pick_active`) :
  il bascule sur le créneau ouvert en cours dès que l'actif est terminé (événement `active-session`) ;
  un créneau ouvert dont la fin est passée est clos si `auto_close` (défaut : non). Un créneau clos automatiquement
  puis rouvert à la main n'est pas reclos (mémoire du thread). Événement front : `session-auto`.
- Répétition (série) : `sessions::create_series` crée d'un coup un créneau ordinaire par date (`domain::recurrence_plan` :
  jours 1 = lundi … 7, une semaine sur N comptée depuis la semaine du premier, jusqu'à une date ou N créneaux, fériés
  français sautés en option ; 200 créneaux / 1 an au plus). Table `session_series`, colonne `sessions.series_id`.
  Modifier / supprimer avec une portée (`SeriesScope` : ce créneau, celui-ci et les suivants, toute la série) ne touche
  que les créneaux encore **prévus** ; « ce créneau seulement » le sort de la série. Les vacances ne sont pas gérées.
- Sources : `badge`, `manual` (correction du prof), `auto` (clôture).
- UID stocké au format `04:24:A5:82:E6:19:90` (`nfc::format_uid`). Les UID aléatoires (4 octets commençant par `0x08`) sont refusés.
- **Plusieurs créneaux ouverts** en même temps (TD en parallèle…) : tous reçoivent les badges. `domain::pick_scan_session`
  choisit, parmi les créneaux ouverts où l'étudiant est attendu (ou a déjà une ligne) : d'abord ceux dont la fenêtre
  (`début − avance` → fin) contient l'heure du badge, puis ceux où le badge change quelque chose (pas déjà présent/retard),
  puis le créneau affiché dans l'écran d'émargement (« actif », `set_active_session`), puis le plus tôt commencé.
  Attendu nulle part → `not_expected` : l'écran d'émargement propose de l'ajouter au créneau ouvert choisi.
  Repères A, B, C… = rang parmi les ouverts (début, puis id), mêmes couleurs dans l'appli et sur la borne.
- Multi-lecteurs : en PC/SC, un thread par lecteur (clé = nom PC/SC) ; un superviseur détecte les lecteurs branchés en cours de route. Tous alimentent les mêmes créneaux ouverts. L'anti-rebond de 3 s est par lecteur. L'USB direct et le simulé restent mono-lecteur. Le front reçoit une vue agrégée `ReadersStatus` (événement `reader-status`).

## Conventions

- Logique métier dans `badgeuse-core` (pure si possible, dans `domain.rs`) et testée. Les commandes Tauri restent des passe-plats.
- **Schéma** : ne jamais modifier une migration existante. Ajouter `migrations/00N_xxx.sql` et l'enregistrer dans `db::MIGRATIONS`.
- Toute modification d'un type de `model.rs` doit être répercutée dans `src/lib/types.ts`.
- Arguments des commandes en camelCase côté JS (`programId`), champs des structs en snake_case.
- Code et identifiants en anglais. Interface, messages d'erreur et commentaires en français.
- Svelte 5 runes uniquement (`$state`, `$derived`, `$props`, `onclick`), pas de stores Svelte 4.
- Les erreurs Rust (`badgeuse_core::Error`) arrivent au front en chaîne : les afficher via `guard()`.

## Données personnelles (RGPD)

Tout reste en local : aucun service externe, aucune télémétrie, aucun CDN ni police distante. Seule exception vers Internet :
la recherche de mise à jour de l'appli (`app_update.rs`, réglage `app_update_check`, désactivable) lit `latest.json` de la
release GitHub et télécharge le paquet signé ; aucune donnée n'est envoyée. Le reste du trafic réseau autorisé est celui des
bornes (Raspberry Pi) vers l'appli du PC de l'enseignant, **sur le réseau local** :
- l'appli ne fait que répondre (désactivé par défaut) ; jeton obligatoire, jamais de borne acceptée sans jeton ;
- HTTP en clair (pas de TLS) : le jeton circule en clair sur le LAN, ne jamais exposer le port vers Internet ;
- la borne ne reçoit que prénom + initiale du nom (jamais numéro étudiant ni e-mail), et les totaux présents / attendus du créneau
  ouvert (`remote::Progress`, barre « 10 / 24 présents » de l'écran d'attente) ; sa file ne contient que UID + heure
  et se vide à la transmission ; `remote_scans` (UID + heure) est purgée au bout de 30 jours.
Les sauvegardes et les exports se font à la main par l'utilisateur. Purge de fin d'année : supprimer la promotion (cascade).

## Tests manuels

- Lecteur simulé : `BADGEUSE_READER=mock`, import de `fixtures/etudiants.csv`, création d'un créneau, puis badges avec des UID inventés.
- Vrai lecteur : la carte de test connue a l'UID `04:24:A5:82:E6:19:90` (DESFire, SAK 0x20).
