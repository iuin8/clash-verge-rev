//! Isolated acceptance for the materialized Profile Bundle.
//!
//! Each test redirects the process to a temporary home (serialized by a process
//! wide lock) so it never reads or writes real application data.
//!
//! Run with `cargo test --test bundle_acceptance`.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use app_lib::{
    config::{IProfiles, PrfItem, bundle},
    utils::dirs,
};
use clash_verge_draft::Draft;
use serde_yaml_ng::Mapping;
use std::{
    env,
    ffi::OsString,
    fs,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    previous_home: Option<OsString>,
    previous_data_home: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new() -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = env::temp_dir().join(format!(
            "cvr-bundle-acceptance-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let previous_home = env::var_os("HOME");
        let previous_data_home = env::var_os("XDG_DATA_HOME");
        // SAFETY: the process-wide HOME_LOCK serializes every test in this binary.
        unsafe {
            env::set_var("HOME", &root);
            env::set_var("XDG_DATA_HOME", root.join("data"));
        }
        Self {
            root,
            previous_home,
            previous_data_home,
            _guard: guard,
        }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        // SAFETY: same serialization as `new`.
        unsafe {
            match self.previous_home.take() {
                Some(value) => env::set_var("HOME", value),
                None => env::remove_var("HOME"),
            }
            match self.previous_data_home.take() {
                Some(value) => env::set_var("XDG_DATA_HOME", value),
                None => env::remove_var("XDG_DATA_HOME"),
            }
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn uids(list: &[&str]) -> Vec<tristr::alias::String> {
    list.iter().map(|uid| (*uid).into()).collect()
}

fn item(uid: &str, itype: &str) -> PrfItem {
    PrfItem {
        uid: Some(uid.into()),
        itype: Some(itype.into()),
        file: Some(format!("{uid}.yaml").into()),
        ..PrfItem::default()
    }
}

fn profile(proxies: &[(&str, &str)], rules: &[&str]) -> String {
    let mut yaml = String::from("proxies:\n");
    for (name, server) in proxies {
        yaml.push_str(&format!(
            "  - name: {name}\n    type: ss\n    server: {server}\n    port: 443\n    cipher: aes-128-gcm\n    password: secret\n"
        ));
    }
    yaml.push_str("rules:\n");
    for rule in rules {
        yaml.push_str(&format!("  - {rule}\n"));
    }
    yaml
}

fn write_member(name: &str, content: &str) {
    let profiles_dir = dirs::app_profiles_dir().unwrap();
    fs::create_dir_all(&profiles_dir).unwrap();
    fs::write(profiles_dir.join(format!("{name}.yaml")), content).unwrap();
}

fn read_generated() -> String {
    fs::read_to_string(bundle::generated_path().unwrap()).unwrap()
}

fn profiles(items: Vec<PrfItem>, current: &str) -> IProfiles {
    IProfiles {
        current: Some(current.into()),
        items: Some(items),
    }
}

fn setup_two_members() -> IProfiles {
    write_member("alpha", &profile(&[("alpha", "a.example")], &["MATCH,DIRECT"]));
    write_member(
        "beta",
        &profile(&[("beta", "b.example")], &["DOMAIN,beta.example,DIRECT"]),
    );
    profiles(vec![item("alpha", "remote"), item("beta", "local")], "alpha")
}

#[tokio::test]
async fn generated_profile_is_plain_and_refreshes_when_a_member_changes() {
    let _home = TempHome::new();
    let mut profiles = setup_two_members();
    bundle::upsert_item(&mut profiles);
    profiles.current = Some(bundle::BUNDLE_UID.into());

    let mut generated = bundle::generate(&profiles, &uids(&["alpha", "beta"]))
        .await
        .expect("members are valid");
    assert_eq!(generated.meta.members, uids(&["alpha", "beta"]));
    assert!(generated.yaml.contains("alpha"));
    assert!(generated.yaml.contains("beta"));
    generated.meta.validated = true;

    bundle::write(&generated).await.unwrap();
    let parsed: Mapping = serde_yaml_ng::from_str(&read_generated()).unwrap();
    assert!(
        parsed.get("proxies").is_some(),
        "the generated file must be a plain Clash profile"
    );
    assert!(
        parsed.get("members").is_none(),
        "bundle metadata must not leak into the profile"
    );

    let meta = bundle::load_meta().await.unwrap().expect("metadata written");
    assert!(!bundle::is_stale(&profiles, &meta).await.unwrap());

    // The generated file is bundle-owned: a manual edit is detected and restored.
    fs::write(bundle::generated_path().unwrap(), "# tampered\n").unwrap();
    assert!(
        bundle::is_stale(&profiles, &meta).await.unwrap(),
        "a manually edited generated file must be detected as stale"
    );
    let restored = bundle::refresh(&profiles, false, true).await.unwrap().unwrap();
    assert!(restored.regenerated);
    bundle::mark_validated().await.unwrap();
    assert!(
        read_generated().contains("alpha"),
        "refresh must restore the generated profile"
    );

    // A member change must mark the bundle stale; refreshing must regenerate it.
    write_member(
        "beta",
        &profile(&[("beta-renamed", "b.example")], &["DOMAIN,beta.example,DIRECT"]),
    );
    assert!(
        bundle::is_stale(&profiles, &meta).await.unwrap(),
        "a changed member source must be detected as stale"
    );
    let outcome = bundle::refresh(&profiles, false, true)
        .await
        .unwrap()
        .expect("bundle exists");
    assert!(outcome.regenerated);
    let regenerated = read_generated();
    assert!(regenerated.contains("beta-renamed"));
    assert!(!regenerated.contains("name: beta\n"));

    bundle::mark_validated().await.unwrap();
    let refreshed_meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(!bundle::is_stale(&profiles, &refreshed_meta).await.unwrap());
    let no_op = bundle::refresh(&profiles, false, true).await.unwrap().unwrap();
    assert!(!no_op.regenerated, "a fresh bundle must not be rewritten");
}

#[tokio::test]
async fn deleting_a_member_prunes_metadata_and_regenerates() {
    let _home = TempHome::new();
    write_member("alpha", &profile(&[("alpha", "a.example")], &["MATCH,DIRECT"]));
    write_member(
        "beta",
        &profile(&[("beta", "b.example")], &["DOMAIN,beta.example,DIRECT"]),
    );
    write_member("gamma", &profile(&[("gamma", "c.example")], &["MATCH,DIRECT"]));
    let mut profiles = profiles(
        vec![item("alpha", "remote"), item("beta", "local"), item("gamma", "remote")],
        "alpha",
    );
    bundle::upsert_item(&mut profiles);

    let generated = bundle::generate(&profiles, &uids(&["alpha", "beta", "gamma"]))
        .await
        .unwrap();
    bundle::write(&generated).await.unwrap();

    let meta = bundle::load_meta().await.unwrap().unwrap();
    let bundle::PrunePlan::Regenerate(remaining) = bundle::plan_prune(&meta, "beta") else {
        panic!("three members must regenerate, not tear down");
    };
    assert_eq!(remaining, uids(&["alpha", "gamma"]));

    bundle::regenerate(&profiles, &remaining, true).await.unwrap();
    let regenerated = read_generated();
    assert!(regenerated.contains("alpha"));
    assert!(
        !regenerated.contains("name: beta\n"),
        "deleted member must not survive regeneration"
    );
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert_eq!(meta.members, uids(&["alpha", "gamma"]));

    let bundle::PrunePlan::RemoveBundle = bundle::plan_prune(&meta, "alpha") else {
        panic!("dropping below two members must tear the bundle down");
    };
}

#[tokio::test]
async fn legacy_merged_json_migrates_once_and_is_archived() {
    let _home = TempHome::new();
    let profiles = setup_two_members();
    let app_home = dirs::app_home_dir().unwrap();
    fs::create_dir_all(&app_home).unwrap();
    let legacy = app_home.join("merged.json");
    fs::write(&legacy, r#"{"uids":["alpha","beta"]}"#).unwrap();

    let draft = Draft::new(profiles);
    let outcome = bundle::migrate_legacy(&draft, true).await.unwrap();
    assert!(outcome.migrated);
    assert!(!legacy.exists(), "the legacy store must be moved");
    assert!(legacy.with_file_name("merged.json.migrated").is_file());

    let snapshot = draft.latest_arc();
    let bundle_item = snapshot.get_item(bundle::BUNDLE_UID).expect("bundle item created");
    assert_eq!(bundle_item.itype.as_deref(), Some("local"));
    assert_eq!(bundle_item.file.as_deref(), Some(bundle::BUNDLE_FILE));
    assert_eq!(snapshot.current.as_deref(), Some(bundle::BUNDLE_UID));
    assert!(bundle::generated_path().unwrap().is_file());
    assert!(bundle::meta_path().unwrap().is_file());
    let migrated_meta = bundle::load_meta().await.unwrap().unwrap();
    assert_eq!(migrated_meta.version, bundle::META_VERSION);
    assert!(
        !migrated_meta.validated,
        "migration without a runtime apply must stay unvalidated"
    );

    // Idempotent: a second run must not duplicate or re-create anything.
    let outcome = bundle::migrate_legacy(&draft, true).await.unwrap();
    assert!(!outcome.migrated);
    assert_eq!(
        draft
            .latest_arc()
            .items
            .as_ref()
            .unwrap()
            .iter()
            .filter(|item| item.uid.as_deref() == Some(bundle::BUNDLE_UID))
            .count(),
        1
    );
}

#[tokio::test]
async fn corrupt_legacy_state_is_archived_never_deleted() {
    let _home = TempHome::new();
    let profiles = setup_two_members();
    let app_home = dirs::app_home_dir().unwrap();
    fs::create_dir_all(&app_home).unwrap();
    let legacy = app_home.join("merged.json");
    fs::write(&legacy, "{ definitely not json").unwrap();

    let draft = Draft::new(profiles);
    let outcome = bundle::migrate_legacy(&draft, true).await.unwrap();
    assert!(!outcome.migrated);
    assert!(draft.latest_arc().get_item(bundle::BUNDLE_UID).is_err());

    let archived = outcome.archived.expect("corrupt state must be archived");
    assert!(archived.is_file());
    assert!(archived.file_name().unwrap().to_string_lossy().contains("corrupt-"));
    assert_eq!(fs::read_to_string(&archived).unwrap(), "{ definitely not json");
}

#[tokio::test]
async fn failed_update_can_restore_the_previous_artifacts_before_any_runtime_rebuild() {
    let _home = TempHome::new();
    let mut profiles = setup_two_members();
    bundle::upsert_item(&mut profiles);

    let mut old = bundle::generate(&profiles, &uids(&["alpha", "beta"])).await.unwrap();
    old.meta.validated = true;
    bundle::write(&old).await.unwrap();
    let old_generated = fs::read(bundle::generated_path().unwrap()).unwrap();
    let old_meta = fs::read(bundle::meta_path().unwrap()).unwrap();

    let snapshot = bundle::snapshot_artifacts().await.unwrap();
    let mut proposed_profiles = profiles.clone();
    proposed_profiles.items.as_mut().unwrap().swap(0, 1);
    let mut proposed = bundle::generate(&proposed_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    proposed.meta.validated = true;
    bundle::write(&proposed).await.unwrap();
    assert_ne!(fs::read(bundle::generated_path().unwrap()).unwrap(), old_generated);

    // Failure paths must restore artifacts before the runtime is rebuilt from
    // the rolled-back profile; the restored bytes are what that rebuild reads.
    bundle::restore_artifacts(&snapshot).await.unwrap();
    assert_eq!(fs::read(bundle::generated_path().unwrap()).unwrap(), old_generated);
    assert_eq!(fs::read(bundle::meta_path().unwrap()).unwrap(), old_meta);
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(!bundle::is_stale(&profiles, &meta).await.unwrap());
}

#[tokio::test]
async fn refresh_never_recreates_artifacts_without_a_bundle_item() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);
    let generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    bundle::write(&generated).await.unwrap();
    let before = fs::read(bundle::generated_path().unwrap()).unwrap();

    let orphaned = profiles(vec![item("alpha", "remote"), item("beta", "local")], "alpha");
    let refreshed = bundle::refresh(&orphaned, true, true).await.unwrap();
    assert!(refreshed.is_none(), "a missing bundle item must not be regenerated");
    assert_eq!(fs::read(bundle::generated_path().unwrap()).unwrap(), before);

    assert!(bundle::cleanup_orphans(&orphaned).await.unwrap());
    assert!(!bundle::generated_path().unwrap().exists());
    assert!(!bundle::meta_path().unwrap().exists());
    assert!(
        !bundle::cleanup_orphans(&orphaned).await.unwrap(),
        "cleanup is idempotent"
    );
}

#[tokio::test]
async fn unvalidated_artifacts_stay_stale_until_marked_validated() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);
    bundle_profiles.current = Some(bundle::BUNDLE_UID.into());

    let generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    assert!(!generated.meta.validated);
    bundle::write(&generated).await.unwrap();

    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(
        bundle::is_stale(&bundle_profiles, &meta).await.unwrap(),
        "an unvalidated pair must never be reported fresh"
    );

    assert!(bundle::mark_validated().await.unwrap());
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(meta.validated);
    assert!(!bundle::is_stale(&bundle_profiles, &meta).await.unwrap());
    assert!(!bundle::mark_validated().await.unwrap(), "marking is idempotent");
}

#[tokio::test]
async fn metadata_member_order_tampering_invalidates_freshness() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);

    let mut generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    generated.meta.validated = true;
    bundle::write(&generated).await.unwrap();
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(!bundle::is_stale(&bundle_profiles, &meta).await.unwrap());

    let mut tampered = meta.clone();
    tampered.members.swap(0, 1);
    bundle::save_meta(&tampered).await.unwrap();
    let reloaded = bundle::load_meta().await.unwrap().unwrap();
    assert_eq!(reloaded.members, uids(&["beta", "alpha"]));
    assert!(
        bundle::is_stale(&bundle_profiles, &reloaded).await.unwrap(),
        "member order tampering must invalidate freshness"
    );
    let generated_before = fs::read(bundle::generated_path().unwrap()).unwrap();
    assert!(
        bundle::refresh(&bundle_profiles, true, true).await.is_err(),
        "a tampered member order must be refused, not regenerated into"
    );
    assert_eq!(
        fs::read(bundle::generated_path().unwrap()).unwrap(),
        generated_before,
        "refusing a tampered refresh must not touch artifacts"
    );
}

#[tokio::test]
async fn priority_follows_profile_card_order_and_detects_order_drift() {
    let _home = TempHome::new();
    let mut profiles = setup_two_members();
    bundle::upsert_item(&mut profiles);
    profiles.current = Some(bundle::BUNDLE_UID.into());

    // Input order is irrelevant: generation always follows the Profile card order.
    let mut generated = bundle::generate(&profiles, &uids(&["beta", "alpha"])).await.unwrap();
    assert_eq!(generated.meta.members, uids(&["alpha", "beta"]));
    generated.meta.validated = true;
    bundle::write(&generated).await.unwrap();
    let before = fs::read(bundle::generated_path().unwrap()).unwrap();
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(!bundle::is_stale(&profiles, &meta).await.unwrap());

    // Dragging a card changes the desired priority; the snapshot becomes stale.
    profiles.items.as_mut().unwrap().swap(0, 1);
    assert!(
        bundle::is_stale(&profiles, &meta).await.unwrap(),
        "card-order drift must mark the generated bundle stale"
    );
    let refreshed = bundle::refresh(&profiles, false, true).await.unwrap().unwrap();
    assert!(refreshed.regenerated);
    assert_eq!(refreshed.meta.members, uids(&["beta", "alpha"]));
    bundle::mark_validated().await.unwrap();
    let after = fs::read(bundle::generated_path().unwrap()).unwrap();
    assert_ne!(before, after);
    let text = std::string::String::from_utf8(after).unwrap();
    assert!(
        text.find("name: beta").unwrap() < text.find("name: alpha").unwrap(),
        "generated priority must follow the new card order"
    );
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert_eq!(meta.members, uids(&["beta", "alpha"]));
    assert!(!bundle::is_stale(&profiles, &meta).await.unwrap());
}

#[tokio::test]
async fn migration_requires_validation_when_validation_is_unavailable() {
    let _home = TempHome::new();
    let profiles = setup_two_members();
    let app_home = dirs::app_home_dir().unwrap();
    fs::create_dir_all(&app_home).unwrap();
    let legacy = app_home.join("merged.json");
    fs::write(&legacy, r#"{"uids":["alpha","beta"]}"#).unwrap();

    let draft = Draft::new(profiles);
    // No app handle in this test => validator unavailable => no write, legacy kept
    // and the migration reports "not migrated" so the next start retries.
    let outcome = bundle::migrate_legacy(&draft, false).await.unwrap();
    assert!(!outcome.migrated);
    assert!(outcome.archived.is_none());
    assert!(legacy.is_file(), "legacy state must be kept for retry");
    assert!(draft.latest_arc().get_item(bundle::BUNDLE_UID).is_err());
    assert!(!bundle::generated_path().unwrap().exists());

    // An immediate-apply caller may write unvalidated output; it stays stale.
    let outcome = bundle::migrate_legacy(&draft, true).await.unwrap();
    assert!(outcome.migrated);
    assert!(!bundle::load_meta().await.unwrap().unwrap().validated);
}

#[tokio::test]
async fn partial_generated_write_is_rolled_back_before_reporting_failure() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);
    let mut generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    generated.meta.validated = true;
    bundle::write(&generated).await.unwrap();
    let old_generated = fs::read(bundle::generated_path().unwrap()).unwrap();
    let old_meta = fs::read(bundle::meta_path().unwrap()).unwrap();

    let artifacts = bundle::snapshot_artifacts().await.unwrap();
    // Simulate a crash/failure between generated and metadata writes.
    bundle::write_generated("# partial bundle write\n").await.unwrap();
    assert_ne!(fs::read(bundle::generated_path().unwrap()).unwrap(), old_generated);

    bundle::restore_artifacts(&artifacts).await.unwrap();
    assert_eq!(fs::read(bundle::generated_path().unwrap()).unwrap(), old_generated);
    assert_eq!(fs::read(bundle::meta_path().unwrap()).unwrap(), old_meta);
}

#[tokio::test]
async fn metadata_without_member_fingerprint_is_refused_and_requires_bundle_recreation() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);
    bundle_profiles.current = Some(bundle::BUNDLE_UID.into());

    let generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    bundle::write_generated(&generated.yaml).await.unwrap();
    let mut unfingerprinted = generated.meta.clone();
    unfingerprinted.members_sha256 = "".into();
    unfingerprinted.validated = false;
    bundle::save_meta(&unfingerprinted).await.unwrap();

    assert!(bundle::is_stale(&bundle_profiles, &unfingerprinted).await.unwrap());
    assert!(
        bundle::mark_validated().await.is_err(),
        "metadata without a member fingerprint must not be marked validated"
    );
    let unchanged = bundle::load_meta().await.unwrap().unwrap();
    assert!(!unchanged.validated);
    assert!(unchanged.members_sha256.is_empty());

    let error = bundle::refresh(&bundle_profiles, true, true)
        .await
        .expect_err("missing fingerprints are refused, never rewritten");
    assert!(
        format!("{error:#}").contains("delete the bundle to repair"),
        "{error:#}"
    );
    let meta_after_refusal = bundle::load_meta().await.unwrap().unwrap();
    assert!(!meta_after_refusal.validated);
    assert!(meta_after_refusal.members_sha256.is_empty());
    assert_eq!(
        read_generated(),
        generated.yaml,
        "a refused refresh must not touch the generated profile"
    );

    // Deleting the bundle is the repair path; members survive.
    let draft = Draft::new(bundle_profiles);
    let teardown = bundle::teardown(&draft).await.unwrap();
    assert!(teardown.removed);
    assert!(draft.latest_arc().get_item(bundle::BUNDLE_UID).is_err());
    assert!(!bundle::generated_path().unwrap().exists());
    assert!(!bundle::meta_path().unwrap().exists());
    assert!(draft.latest_arc().get_item("alpha").is_ok());
    assert!(draft.latest_arc().get_item("beta").is_ok());
}

#[tokio::test]
async fn v1_metadata_is_rejected_and_bundle_deletion_repairs_it() {
    let _home = TempHome::new();
    let mut profiles = setup_two_members();
    bundle::upsert_item(&mut profiles);
    profiles.current = Some(bundle::BUNDLE_UID.into());
    let draft = Draft::new(profiles);

    let generated = bundle::generate(draft.latest_arc().as_ref(), &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    bundle::write_generated(&generated.yaml).await.unwrap();
    let mut v1 = generated.meta.clone();
    v1.version = 1;
    v1.members_sha256 = bundle::members_fingerprint(1, &v1.members);
    bundle::save_meta(&v1).await.unwrap();

    let error = bundle::load_meta().await.expect_err("v1 metadata is unsupported");
    let message = format!("{error:#}");
    assert!(
        message.contains("unsupported bundle metadata version 1 (expected 2)")
            && message.contains("delete the bundle to repair"),
        "{message}"
    );
    assert!(
        bundle::refresh(draft.latest_arc().as_ref(), true, true).await.is_err(),
        "v1 metadata must not be refreshed or migrated"
    );
    assert!(bundle::generated_path().unwrap().is_file());

    let teardown = bundle::teardown(&draft).await.unwrap();
    assert!(teardown.removed);
    assert!(draft.latest_arc().get_item(bundle::BUNDLE_UID).is_err());
    assert!(!bundle::generated_path().unwrap().exists());
    assert!(!bundle::meta_path().unwrap().exists());
    assert!(draft.latest_arc().get_item("alpha").is_ok());
    assert!(draft.latest_arc().get_item("beta").is_ok());

    // Recreating the bundle writes supported v2 metadata.
    let mut repaired = draft.latest_arc().as_ref().clone();
    bundle::upsert_item(&mut repaired);
    let regenerated = bundle::generate(&repaired, &uids(&["alpha", "beta"])).await.unwrap();
    assert_eq!(regenerated.meta.version, bundle::META_VERSION);
    bundle::write(&regenerated).await.unwrap();
    assert_eq!(bundle::load_meta().await.unwrap().unwrap().version, 2);
}

#[tokio::test]
async fn failed_migration_profiles_save_restores_previous_artifacts() {
    let _home = TempHome::new();
    let profiles = setup_two_members();
    let app_home = dirs::app_home_dir().unwrap();
    fs::create_dir_all(&app_home).unwrap();
    let legacy = app_home.join("merged.json");
    fs::write(&legacy, r#"{"uids":["alpha","beta"]}"#).unwrap();

    fs::create_dir_all(bundle::meta_path().unwrap().parent().unwrap()).unwrap();
    fs::write(bundle::generated_path().unwrap(), "# previous generated\n").unwrap();
    fs::write(bundle::meta_path().unwrap(), "# previous meta\n").unwrap();
    // A directory at profiles.yaml makes the atomic profile save fail after the
    // migrated artifacts have been written.
    fs::create_dir_all(dirs::profiles_path().unwrap()).unwrap();

    let draft = Draft::new(profiles);
    let outcome = bundle::migrate_legacy(&draft, true).await.unwrap();
    assert!(!outcome.migrated);
    assert!(outcome.archived.is_none());
    assert!(legacy.is_file(), "legacy state must be kept for retry");
    assert_eq!(
        fs::read_to_string(bundle::generated_path().unwrap()).unwrap(),
        "# previous generated\n",
        "generated artifact must roll back when profiles persistence fails"
    );
    assert_eq!(
        fs::read_to_string(bundle::meta_path().unwrap()).unwrap(),
        "# previous meta\n",
        "metadata must roll back when profiles persistence fails"
    );
    assert!(draft.latest_arc().get_item(bundle::BUNDLE_UID).is_err());
    assert_eq!(draft.latest_arc().current.as_deref(), Some("alpha"));

    // With no prior artifacts, the same failure leaves no orphaned files behind.
    fs::remove_file(bundle::generated_path().unwrap()).unwrap();
    fs::remove_file(bundle::meta_path().unwrap()).unwrap();
    let outcome = bundle::migrate_legacy(&draft, true).await.unwrap();
    assert!(!outcome.migrated);
    assert!(outcome.archived.is_none());
    assert!(!bundle::generated_path().unwrap().exists());
    assert!(!bundle::meta_path().unwrap().exists());
    assert!(legacy.is_file());
}

#[tokio::test]
async fn inactive_bundle_with_current_member_does_not_refresh_or_validate() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);

    let mut generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    generated.meta.validated = true;
    bundle::write(&generated).await.unwrap();
    let before_generated = fs::read(bundle::generated_path().unwrap()).unwrap();
    let before_meta = fs::read(bundle::meta_path().unwrap()).unwrap();

    // The bundle is inactive and the saved member is the current profile:
    // `affects_runtime` would be true, but bundle validation must stay inactive.
    bundle_profiles.current = Some("alpha".into());
    write_member(
        "beta",
        &profile(&[("beta-renamed", "b.example")], &["DOMAIN,beta.example,DIRECT"]),
    );

    // Correct command wiring uses allow_unvalidated = bundle_active (false):
    // validator unavailable => no write, no fresh marker.
    assert!(bundle::refresh(&bundle_profiles, true, false).await.is_err());
    assert_eq!(fs::read(bundle::generated_path().unwrap()).unwrap(), before_generated);
    assert_eq!(fs::read(bundle::meta_path().unwrap()).unwrap(), before_meta);
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(
        bundle::is_stale(&bundle_profiles, &meta).await.unwrap(),
        "the changed member keeps the inactive bundle stale"
    );

    // Activation refreshes (validator unavailable, immediate-apply path) and only
    // the following apply may mark it validated.
    bundle_profiles.current = Some(bundle::BUNDLE_UID.into());
    let refreshed = bundle::refresh(&bundle_profiles, false, true).await.unwrap().unwrap();
    assert!(refreshed.regenerated);
    assert!(read_generated().contains("beta-renamed"));
    assert!(!bundle::load_meta().await.unwrap().unwrap().validated);
    assert!(bundle::mark_validated().await.unwrap());
}

#[tokio::test]
async fn inactive_refresh_ignores_caller_allow_unvalidated() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);
    let mut generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    generated.meta.validated = true;
    bundle::write(&generated).await.unwrap();
    let before_generated = fs::read(bundle::generated_path().unwrap()).unwrap();
    let before_meta = fs::read(bundle::meta_path().unwrap()).unwrap();
    // Inactive bundle: even a caller that asks for an immediate-apply write must
    // not persist unvalidated output.
    bundle_profiles.current = Some("alpha".into());
    write_member(
        "beta",
        &profile(&[("beta-renamed", "b.example")], &["DOMAIN,beta.example,DIRECT"]),
    );
    assert!(
        bundle::refresh(&bundle_profiles, true, true).await.is_err(),
        "inactive refresh must force allow_unvalidated=false"
    );
    assert_eq!(fs::read(bundle::generated_path().unwrap()).unwrap(), before_generated);
    assert_eq!(fs::read(bundle::meta_path().unwrap()).unwrap(), before_meta);
    // The active bundle is still allowed to write on an immediate-apply path.
    bundle_profiles.current = Some(bundle::BUNDLE_UID.into());
    let refreshed = bundle::refresh(&bundle_profiles, true, true).await.unwrap().unwrap();
    assert!(refreshed.regenerated);
    assert!(read_generated().contains("beta-renamed"));
    assert!(!bundle::load_meta().await.unwrap().unwrap().validated);
    assert!(bundle::mark_validated().await.unwrap());
}
#[tokio::test]
async fn mark_validated_requires_the_recorded_generated_file() {
    let _home = TempHome::new();
    let mut bundle_profiles = setup_two_members();
    bundle::upsert_item(&mut bundle_profiles);
    bundle_profiles.current = Some(bundle::BUNDLE_UID.into());
    let generated = bundle::generate(&bundle_profiles, &uids(&["alpha", "beta"]))
        .await
        .unwrap();
    let original_generated = generated.yaml.clone();
    bundle::write(&generated).await.unwrap();
    // Concurrent/replaced generated file must not be marked validated.
    fs::write(bundle::generated_path().unwrap(), "# replaced by another writer\n").unwrap();
    assert!(bundle::mark_validated().await.is_err());
    let meta = bundle::load_meta().await.unwrap().unwrap();
    assert!(!meta.validated);
    // Restoring the recorded bytes allows marking again.
    bundle::write_generated(&original_generated).await.unwrap();
    assert!(bundle::mark_validated().await.unwrap());
    // Missing generated hash is refused too.
    let mut no_hash = bundle::load_meta().await.unwrap().unwrap();
    no_hash.validated = false;
    no_hash.generated_sha256 = "".into();
    bundle::save_meta(&no_hash).await.unwrap();
    assert!(bundle::mark_validated().await.is_err());
    assert!(!bundle::load_meta().await.unwrap().unwrap().validated);
}
