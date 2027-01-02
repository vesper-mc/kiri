mod common;

use std::fs;

use kiri_core::{
    instance::{Instance, InstanceId},
    paths::Paths,
    registry::instance::InstanceRegistry,
    running::{self, RunId, RunningInstance, StartedProcess},
};
use kiri_meta::side::Side;
use kiri_registry::PersistedRegistry;

#[test]
fn run_ids_are_unique_and_validated() {
    let first = RunId::generate();
    let second = RunId::generate();
    assert_ne!(first, second);
    assert_eq!(RunId::parse(first.as_str()), Some(first));
    assert_eq!(RunId::parse("abc_123-XYZ").unwrap().as_str(), "abc_123-XYZ");
    for invalid in ["", ".hidden", "../escape", "a/b", "a.json", "a b"] {
        assert_eq!(RunId::parse(invalid), None, "{invalid}");
    }
}

#[test]
fn started_process_and_running_instance_round_trip_json() {
    let mut instance = Instance::new("main", "1.20.1");
    assert_eq!(StartedProcess::of(&instance), StartedProcess::Java);
    instance.wrapper_command = vec!["gamemoderun".to_owned()];
    assert_eq!(StartedProcess::of(&instance), StartedProcess::Wrapper);

    let record = RunningInstance {
        id: RunId::parse("run_1").unwrap(),
        instance_id: InstanceId::parse("inst1").unwrap(),
        instance: "main".to_owned(),
        side: Side::Server,
        client: Some("Alice".to_owned()),
        pid: 42,
        pgid: Some(42),
        process: StartedProcess::Wrapper,
        background: true,
        started_at: 1_700_000_000,
        game_directory: "/tmp/game".into(),
        output_log: Some("/tmp/runs/run_1.log".into()),
        java_runtime: Some("java-runtime-delta".to_owned()),
    };
    let encoded = serde_json::to_string(&record).unwrap();
    let decoded: RunningInstance = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, record);

    let mut without_runtime = serde_json::to_value(&record).unwrap();
    without_runtime
        .as_object_mut()
        .unwrap()
        .remove("javaRuntime");
    let decoded_without: RunningInstance = serde_json::from_value(without_runtime).unwrap();
    assert_eq!(decoded_without.java_runtime, None);
}

#[test]
fn cleanup_removes_archived_instance_and_client_logs() {
    let paths = Paths::new(common::fresh_dir("running-cleanup"));
    let instance_id = InstanceId::parse("inst1").unwrap();
    let main_log = paths.last_run_log(&instance_id, None).unwrap();
    let alice_log = paths.last_run_log(&instance_id, Some("Alice")).unwrap();
    let bob_log = paths.last_run_log(&instance_id, Some("Bob")).unwrap();
    for file in [&main_log, &alice_log, &bob_log] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "log").unwrap();
    }

    running::cleanup_client(&paths, &instance_id, "Alice");
    assert!(!alice_log.exists());
    assert!(bob_log.is_file());
    assert!(main_log.is_file());

    running::cleanup_instance(&paths, &instance_id);
    assert!(!paths.last_run_logs_dir(&instance_id).exists());
}

#[test]
fn list_prunes_broken_json_when_unlocked() {
    let paths = Paths::new(common::fresh_dir("running-broken-json"));
    fs::create_dir_all(paths.runs()).unwrap();
    let id = RunId::parse("broken1").unwrap();
    fs::write(paths.run_json(&id), "{not json").unwrap();
    fs::write(paths.run_lock(&id), "").unwrap();

    assert!(running::list(&paths).unwrap().is_empty());
    assert!(!paths.run_json(&id).exists());
    assert!(!paths.run_lock(&id).exists());
}

#[test]
fn a_dead_run_is_not_alive_while_someone_else_checks_it() {
    let paths = Paths::new(common::fresh_dir("running-concurrent-check"));
    fs::create_dir_all(paths.runs()).unwrap();
    let id = RunId::parse("dead1").unwrap();
    let run = RunningInstance {
        id: id.clone(),
        instance_id: InstanceId::parse("inst1").unwrap(),
        instance: "main".to_owned(),
        side: Side::Client,
        client: None,
        pid: 1,
        pgid: None,
        process: StartedProcess::Java,
        background: false,
        started_at: 1_700_000_000,
        game_directory: "/tmp/game".into(),
        output_log: None,
        java_runtime: None,
    };
    let _other_check = kiri_fs::FileLock::shared(paths.run_lock(&id)).unwrap();

    assert!(!running::is_alive(&paths, &run).unwrap());
}

#[cfg(unix)]
mod unix {
    use std::{
        collections::BTreeMap,
        path::PathBuf,
        time::{Duration, Instant},
    };

    use kiri_core::{
        game_lock::{hold_client, hold_while_running, require_stopped},
        game_process::GameProcess,
        launch::LaunchCommand,
        time::unix_seconds,
    };
    use kiri_fs::FileLock;

    use super::*;

    const PATIENT: Duration = Duration::from_secs(10);

    fn script_command(dir: &std::path::Path, body: &str) -> LaunchCommand {
        LaunchCommand {
            executable: PathBuf::from("/bin/sh"),
            arguments: vec!["-c".to_owned(), body.to_owned()],
            working_directory: dir.to_owned(),
            env: BTreeMap::new(),
        }
    }

    fn setup_instance(test: &str) -> (Paths, Instance) {
        let paths = Paths::new(common::fresh_dir(test));
        let mut registry = InstanceRegistry::load(&paths).unwrap();
        registry.add(Instance::new("main", "1.20.1")).unwrap();
        let stored = common::stored(&paths, "main");
        (paths, stored)
    }

    async fn wait_for_file(path: &std::path::Path) {
        let deadline = Instant::now() + PATIENT;
        while !path.is_file() {
            assert!(Instant::now() < deadline, "timed out waiting for {path:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn wait_for_exit(paths: &Paths, run: &RunningInstance) {
        let deadline = Instant::now() + PATIENT;
        while running::is_alive(paths, run).unwrap() {
            assert!(Instant::now() < deadline, "timed out waiting for exit");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn background_process_captures_output_and_keeps_locks_after_detach() {
        let (paths, instance) = setup_instance("running-bg-detach");
        let game_dir = paths.instance_game_dir(&instance.id);
        fs::create_dir_all(&game_dir).unwrap();
        let ready = game_dir.join("ready");
        let run_id = RunId::generate();
        let log_path = paths.run_log(&run_id);
        let locks = vec![
            hold_while_running(&paths, &instance).unwrap(),
            hold_client(&paths, &instance, "Alice").unwrap(),
            running::hold_run_lock(&paths, &run_id).unwrap(),
        ];

        let command = script_command(
            &game_dir,
            "echo out-line; echo err-line >&2; echo ok > ready; sleep 30",
        );
        let process = GameProcess::spawn_background(&command, locks, &log_path).unwrap();
        let record = RunningInstance {
            id: run_id.clone(),
            instance_id: instance.id.clone(),
            instance: instance.name.clone(),
            side: Side::Client,
            client: Some("Alice".to_owned()),
            pid: process.pid(),
            pgid: process.group_id(),
            process: StartedProcess::Java,
            background: true,
            started_at: unix_seconds(),
            game_directory: game_dir,
            output_log: Some(log_path.clone()),
            java_runtime: None,
        };
        running::register(&paths, &record).unwrap();
        process.detach();

        wait_for_file(&ready).await;
        assert!(require_stopped(&paths, &instance).is_err());
        assert!(hold_client(&paths, &instance, "Alice").is_err());
        assert!(running::is_alive(&paths, &record).unwrap());

        let listed = running::list(&paths).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].pid, record.pid);

        let log = fs::read_to_string(&log_path).unwrap();
        assert!(log.contains("out-line"), "{log}");
        assert!(log.contains("err-line"), "{log}");

        let outcome = running::stop(&paths, &record, true, PATIENT).await.unwrap();
        assert!(outcome.forced);
        assert!(running::list(&paths).unwrap().is_empty());
        assert!(require_stopped(&paths, &instance).is_ok());
        assert!(hold_client(&paths, &instance, "Alice").is_ok());
    }

    #[tokio::test]
    async fn list_refreshes_renamed_instances_and_archives_exited_logs() {
        let (paths, instance) = setup_instance("running-rename-archive");
        let game_dir = paths.instance_game_dir(&instance.id);
        fs::create_dir_all(&game_dir).unwrap();
        let ready = game_dir.join("ready");
        let release = game_dir.join("release");
        let run_id = RunId::generate();
        let log_path = paths.run_log(&run_id);
        let run_lock = running::hold_run_lock(&paths, &run_id).unwrap();

        let command = script_command(
            &game_dir,
            "echo bye-output; echo ok > ready; i=0; while [ ! -f release ] && [ $i -lt 300 ]; do sleep 0.05; i=$((i+1)); done",
        );
        let process = GameProcess::spawn_background(&command, vec![run_lock], &log_path).unwrap();
        let record = RunningInstance {
            id: run_id.clone(),
            instance_id: instance.id.clone(),
            instance: instance.name.clone(),
            side: Side::Client,
            client: None,
            pid: process.pid(),
            pgid: process.group_id(),
            process: StartedProcess::Java,
            background: true,
            started_at: unix_seconds(),
            game_directory: game_dir,
            output_log: Some(log_path.clone()),
            java_runtime: None,
        };
        running::register(&paths, &record).unwrap();
        process.detach();

        wait_for_file(&ready).await;
        let mut registry = InstanceRegistry::load(&paths).unwrap();
        registry.rename("main", "renamed").unwrap();

        let live = running::list(&paths).unwrap();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].instance, "renamed");

        fs::write(&release, "go").unwrap();
        wait_for_exit(&paths, &record).await;

        assert!(running::list(&paths).unwrap().is_empty());
        assert!(!paths.run_json(&run_id).exists());
        assert!(!paths.run_lock(&run_id).exists());
        assert!(!log_path.exists());
        let archived = paths.last_run_log(&instance.id, None).unwrap();
        assert!(
            fs::read_to_string(&archived)
                .unwrap()
                .contains("bye-output")
        );
    }

    #[tokio::test]
    async fn stop_allows_graceful_exit_and_kills_stuck_processes() {
        let (paths, instance) = setup_instance("running-stop-modes");
        let game_dir = paths.instance_game_dir(&instance.id);
        fs::create_dir_all(&game_dir).unwrap();

        let ready_grace = game_dir.join("ready-grace");
        let saved = game_dir.join("saved");
        let grace_id = RunId::generate();
        let grace_lock = running::hold_run_lock(&paths, &grace_id).unwrap();
        let grace_cmd = script_command(
            &game_dir,
            "trap 'echo x > saved; exit 0' TERM; echo ok > ready-grace; sleep 30",
        );
        let grace_proc =
            GameProcess::spawn_background(&grace_cmd, vec![grace_lock], &paths.run_log(&grace_id))
                .unwrap();
        let grace_log = paths.run_log(&grace_id);
        let grace = RunningInstance {
            id: grace_id,
            instance_id: instance.id.clone(),
            instance: instance.name.clone(),
            side: Side::Server,
            client: None,
            pid: grace_proc.pid(),
            pgid: grace_proc.group_id(),
            process: StartedProcess::Java,
            background: true,
            started_at: unix_seconds(),
            game_directory: game_dir.clone(),
            output_log: Some(grace_log),
            java_runtime: None,
        };
        running::register(&paths, &grace).unwrap();
        grace_proc.detach();
        wait_for_file(&ready_grace).await;

        let grace_outcome = running::stop(&paths, &grace, false, PATIENT).await.unwrap();
        assert!(!grace_outcome.forced);
        assert!(saved.is_file());

        let ready_stuck = game_dir.join("ready-stuck");
        let stuck_id = RunId::generate();
        let stuck_lock = running::hold_run_lock(&paths, &stuck_id).unwrap();
        let stuck_cmd = script_command(&game_dir, "trap '' TERM; echo ok > ready-stuck; sleep 30");
        let stuck_proc =
            GameProcess::spawn_background(&stuck_cmd, vec![stuck_lock], &paths.run_log(&stuck_id))
                .unwrap();
        let stuck = RunningInstance {
            id: stuck_id,
            instance_id: instance.id.clone(),
            instance: instance.name.clone(),
            side: Side::Server,
            client: None,
            pid: stuck_proc.pid(),
            pgid: stuck_proc.group_id(),
            process: StartedProcess::Java,
            background: true,
            started_at: unix_seconds(),
            game_directory: game_dir,
            output_log: None,
            java_runtime: None,
        };
        running::register(&paths, &stuck).unwrap();
        stuck_proc.detach();
        wait_for_file(&ready_stuck).await;

        let stuck_outcome = running::stop(&paths, &stuck, false, Duration::from_millis(200))
            .await
            .unwrap();
        assert!(stuck_outcome.forced);
        assert!(!running::is_alive(&paths, &stuck).unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_game_that_survives_the_kill_stays_listed() {
        let (paths, instance) = setup_instance("running-survives-kill");
        let id = RunId::generate();
        let _survivor = running::hold_run_lock(&paths, &id).unwrap();
        let mut decoy = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let run = RunningInstance {
            id,
            instance_id: instance.id.clone(),
            instance: instance.name.clone(),
            side: Side::Client,
            client: None,
            pid: decoy.id(),
            pgid: None,
            process: StartedProcess::Java,
            background: true,
            started_at: unix_seconds(),
            game_directory: paths.instance_game_dir(&instance.id),
            output_log: None,
            java_runtime: None,
        };
        running::register(&paths, &run).unwrap();

        let stopped = running::stop(&paths, &run, true, PATIENT).await;
        decoy.wait().unwrap();

        assert!(stopped.is_err());
        assert_eq!(running::list(&paths).unwrap(), [run]);
    }

    #[tokio::test]
    async fn dropping_un_detached_background_process_kills_it() {
        let (paths, instance) = setup_instance("running-drop-kills");
        let game_dir = paths.instance_game_dir(&instance.id);
        fs::create_dir_all(&game_dir).unwrap();
        let ready = game_dir.join("ready");
        let run_id = RunId::generate();
        let lock_path = paths.run_lock(&run_id);
        let run_lock = running::hold_run_lock(&paths, &run_id).unwrap();
        let command = script_command(&game_dir, "echo ok > ready; sleep 30");

        let process =
            GameProcess::spawn_background(&command, vec![run_lock], &paths.run_log(&run_id))
                .unwrap();
        wait_for_file(&ready).await;
        drop(process);

        let deadline = Instant::now() + PATIENT;
        loop {
            if FileLock::try_exclusive(&lock_path).unwrap().is_some() {
                break;
            }

            assert!(
                Instant::now() < deadline,
                "child lock stayed held after drop"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}
