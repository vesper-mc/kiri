use kiri_core::dedicated_server::log::{Ready, ReadyWatcher};

const DONE: &str = "[12:00:01] [Server thread/INFO]: Done (1.234s)! For help, type \"help\"\n";

#[test]
fn a_server_is_ready_once_it_says_so() {
    let mut watcher = ReadyWatcher::default();

    assert_eq!(
        watcher.observe("[main/INFO]: Preparing level \"world\""),
        None
    );
    assert_eq!(
        watcher.observe("[Server thread/INFO]: Starting Minecraft server on 127.0.0.1:25566\n"),
        None
    );
    assert_eq!(watcher.observe(DONE), Some(Ready { port: Some(25566) }));
    assert_eq!(watcher.observe(DONE), None);
}

#[test]
fn the_port_is_left_out_when_the_log_does_not_name_it() {
    assert_eq!(
        ReadyWatcher::default().observe(DONE),
        Some(Ready { port: None })
    );
}

#[test]
fn old_servers_offer_a_second_help_command() {
    let line = "2013-07-01 12:00:01 [INFO] Done (1.234s)! For help, type \"help\" or \"?\"";

    assert!(ReadyWatcher::default().observe(line).is_some());
}
