use super::*;
use alphex_init::{InitError, RestartPolicy, ServiceState, ServiceSpec};
use alphex_policy::ActionKind;

fn budget(storage_bytes: u64) -> ResourceBudget {
    ResourceBudget {
        memory_bytes: 1024 * 1024,
        cpu_millis: 100,
        storage_bytes,
    }
}

fn policy() -> PolicySet {
    let mut set = PolicySet::new();
    set.allow_action("controller", ActionKind::ManageServices)
        .allow_action("controller", ActionKind::ReadStorage)
        .allow_action("worker", ActionKind::ReadStorage)
        .allow_action("worker", ActionKind::WriteStorage)
        .allow_action("worker", ActionKind::SpawnTask)
        .allow_action("peer", ActionKind::ReadStorage)
        .allow_action("api", ActionKind::SpawnTask);
    set
}

fn runtime() -> SystemRuntime {
    let mut rt = SystemRuntime::with_policy(policy());
    rt.allow_operation("worker", Operation::IpcSend);
    rt.allow_operation("peer", Operation::IpcReceive);
    rt
}

fn register(rt: &mut SystemRuntime, name: &str) -> Result<(), SystemError> {
    rt.register_service("controller", ServiceSpec::new(name), budget(64))
}

#[test]
fn deny_by_default_policy_and_audit() {
    let mut rt = SystemRuntime::new();
    let err = rt
        .register_service(
            "controller",
            ServiceSpec::new("worker"),
            budget(64),
        )
        .expect_err("empty policy must deny registration");
    match err {
        SystemError::PolicyDenied {
            actor,
            operation,
            reason,
        } => {
            assert_eq!(actor, "controller");
            assert_eq!(operation, Operation::ServiceRegister);
            assert!(reason.contains("manage-services"), "reason: {reason}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    let record = rt.last_audit().expect("audit record");
    assert_eq!(record.seq, 1);
    assert_eq!(record.action, "service.register");
    assert_eq!(record.target, "worker");
    assert_eq!(record.outcome, AuditOutcome::Denied);
    assert_eq!(record.code, "policy-denied");
}

#[test]
fn register_validates_name_budget_and_duplicates() {
    let mut rt = runtime();
    let err = rt
        .register_service("controller", ServiceSpec::new("worker"), ResourceBudget::default())
        .expect_err("zero budget");
    assert!(matches!(err, SystemError::InvalidBudget(_)), "err: {err:?}");

    let err = rt.register_service(
        "controller",
        ServiceSpec::new("bad name!"),
        budget(64),
    );
    assert!(matches!(err, Err(SystemError::InvalidServiceName(_))));

    register(&mut rt, "worker").expect("register");
    let err = register(&mut rt, "worker").expect_err("duplicate");
    assert!(matches!(
        err,
        SystemError::Init(InitError::DuplicateService(name)) if name == "worker"
    ));
    assert!(rt.is_registered("worker"));
}

#[test]
fn start_dependency_capability_grant_and_restart() {
    let mut rt = runtime();
    register(&mut rt, "db").expect("register db");
    let api = ServiceSpec::new("api")
        .with_dependency("db")
        .with_capability("read-storage");
    rt.register_service("controller", api, budget(64))
        .expect("register api");

    // Missing granted capability: runtime denies at init gate.
    let err = rt.start_service("controller", "api").expect_err("capability missing");
    assert!(matches!(
        err,
        SystemError::Init(InitError::CapabilityDenied { ref service, ref capability })
            if service == "api" && capability == "read-storage"
    ));
    assert_eq!(rt.service_state("db").unwrap(), ServiceState::Stopped);
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Failed);

    // Grant requires a matching request first.
    let err = rt
        .grant_capability("controller", "api", Capability::ReadStorage)
        .expect_err("not requested");
    assert!(matches!(err, SystemError::CapabilityNotRequested { .. }));

    rt.request_capability("api", Capability::ReadStorage)
        .expect("request");
    rt.grant_capability("controller", "api", Capability::ReadStorage)
        .expect("grant");
    assert!(
        rt.capability_set("api")
            .unwrap()
            .contains(Capability::ReadStorage)
    );

    rt.start_service("controller", "api").expect("start api");
    assert_eq!(rt.service_state("api").unwrap(), ServiceState::Running);
    assert_eq!(rt.service_state("db").unwrap(), ServiceState::Running);

    // Running dependents block stopping the dependency.
    let err = rt.stop_service("controller", "db").expect_err("dependent running");
    assert!(matches!(
        err,
        SystemError::Init(InitError::HasRunningDependents { .. })
    ));

    // Restart works while running and is rejected while stopped.
    rt.restart_service("controller", "api").expect("restart");
    rt.stop_service("controller", "api").expect("stop api");
    let err = rt.restart_service("controller", "api").expect_err("not running");
    assert_eq!(err, SystemError::ServiceNotRunning("api".to_string()));
    rt.stop_service("controller", "db").expect("stop db");

    // Revoking the capability blocks the next start but does not stop a
    // currently running service.
    rt.start_service("controller", "api").expect("start again");
    rt.revoke_capability("controller", "api", Capability::ReadStorage)
        .expect("revoke");
    assert_eq!(rt.service_state("api").unwrap(), ServiceState::Running);
    rt.stop_service("controller", "api").expect("stop api");
    let err = rt.start_service("controller", "api").expect_err("revoked");
    assert!(matches!(err, SystemError::Init(InitError::CapabilityDenied { .. })));

    // Non-manager actors cannot drive lifecycle operations.
    let err = rt.start_service("worker", "db").expect_err("policy denied");
    assert!(matches!(err, SystemError::PolicyDenied { operation: Operation::ServiceStart, .. }));
}

#[test]
fn failure_report_and_self_authorization() {
    let mut rt = runtime();
    let spec = ServiceSpec::new("api").with_restart(RestartPolicy::OnFailure);
    rt.register_service("controller", spec, budget(64)).expect("register");
    rt.start_service("controller", "api").expect("start");

    let report = rt.report_failure("api", "api").expect("self report");
    assert!(report.restart_eligible);
    assert_eq!(report.state, ServiceState::Failed);
    assert_eq!(report.policy, RestartPolicy::OnFailure);
    assert_eq!(rt.service_state("api").unwrap(), ServiceState::Failed);

    let err = rt.report_failure("worker", "api").expect_err("other actor needs policy");
    assert!(matches!(err, SystemError::PolicyDenied { .. }));

    let err = rt.restart_service("controller", "api").expect_err("failed not running");
    assert_eq!(err, SystemError::ServiceNotRunning("api".to_string()));
    rt.start_service("controller", "api").expect("restart after failure");
    assert_eq!(rt.service_state("api").unwrap(), ServiceState::Running);
}

#[test]
fn workspace_files_lifecycle_and_policy() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("register worker");

    // Parent directory must exist before writing.
    let err = rt.fs_write_file("worker", "notes/a.txt", b"hi").expect_err("missing parent");
    assert!(matches!(err, SystemError::Fs(FsError::NotFound)));

    rt.fs_mkdir("worker", "notes").expect("mkdir");
    let err = rt.fs_mkdir("worker", "notes").expect_err("duplicate dir");
    assert!(matches!(err, SystemError::Fs(FsError::AlreadyExists)));

    rt.fs_write_file("worker", "notes/a.txt", b"hello").expect("write");
    assert_eq!(rt.fs_read_file("worker", "notes/a.txt").unwrap(), b"hello");
    assert_eq!(rt.workspace_bytes("worker").unwrap(), 5);

    // Replacing with shorter content must not leave stale trailing bytes.
    rt.fs_write_file("worker", "notes/a.txt", b"hi").expect("replace");
    assert_eq!(rt.fs_read_file("worker", "notes/a.txt").unwrap(), b"hi");
    assert_eq!(rt.workspace_bytes("worker").unwrap(), 2);

    rt.fs_create_file("worker", "empty").expect("create file");
    assert!(rt.fs_read_file("worker", "empty").unwrap().is_empty());
    let err = rt.fs_create_file("worker", "empty").expect_err("exists");
    assert!(matches!(err, SystemError::Fs(FsError::AlreadyExists)));

    // Writing through a file used as a directory is rejected.
    let err = rt.fs_write_file("worker", "empty/x", b"x").expect_err("not a directory");
    assert!(matches!(err, SystemError::Fs(FsError::NotDirectory)));

    rt.fs_delete("worker", "notes/a.txt").expect("delete file");
    let err = rt.fs_read_file("worker", "notes/a.txt").expect_err("deleted");
    assert!(matches!(err, SystemError::Fs(FsError::NotFound)));
    rt.fs_delete("worker", "notes").expect("delete empty dir");
    rt.fs_delete("worker", "empty").expect("delete file");
    assert_eq!(rt.workspace_bytes("worker").unwrap(), 0);

    // Workspaces are per-service: a policy-allowed actor without a
    // workspace cannot read another service's files.
    let err = rt.fs_read_file("controller", "notes").expect_err("no workspace");
    assert_eq!(err, SystemError::UnknownService("controller".to_string()));
    // Workers cannot manage services through the fs entry points.
    let err = rt.fs_write_file("api", "x", b"x").expect_err("no write policy");
    assert!(matches!(err, SystemError::PolicyDenied { operation: Operation::FsWrite, .. }));
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Denied);
}

#[test]
fn workspace_path_validation_and_quota() {
    let mut rt = runtime();
    rt.register_service("controller", ServiceSpec::new("worker"), budget(4))
        .expect("register");
    rt.fs_write_file("worker", "a.txt", b"abcd").expect("write 4 bytes");
    let err = rt.fs_write_file("worker", "a.txt", b"abcde").expect_err("quota");
    match err {
        SystemError::QuotaExceeded {
            service,
            requested,
            quota,
        } => {
            assert_eq!(service, "worker");
            assert_eq!(requested, 5);
            assert_eq!(quota, 4);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    // Failed write preserves previous contents.
    assert_eq!(rt.fs_read_file("worker", "a.txt").unwrap(), b"abcd");

    rt.fs_mkdir("worker", "d").expect("mkdir");
    let err = rt.fs_write_file("worker", "d/x", b"1").expect_err("nested quota");
    assert!(matches!(err, SystemError::QuotaExceeded { .. }));
    rt.fs_delete("worker", "a.txt").expect("delete");
    rt.fs_write_file("worker", "d/x", b"1").expect("fits after delete");

    for bad in ["", "/etc/passwd", "../escape", "a//b", "a/./b", "a/../b"] {
        let err = rt.fs_write_file("worker", bad, b"x");
        assert!(err.is_err(), "path {bad:?} must be rejected");
    }
    let err = rt.fs_write_file("worker", "/abs", b"x").expect_err("absolute");
    assert!(matches!(err, SystemError::InvalidArgument(_)));
    let err = rt.fs_write_file("worker", "../escape", b"x").expect_err("traversal");
    assert!(matches!(err, SystemError::Fs(FsError::InvalidPath)));
    assert_eq!(rt.workspace_bytes("worker").unwrap(), 1);
}

#[test]
fn ipc_allowlist_bounds_and_queue() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("worker");
    register(&mut rt, "peer").expect("peer");
    register(&mut rt, "other").expect("other");

    // Without allowlist entries IPC is denied even for registered services.
    let err = rt.ipc_send("other", "peer", b"x").expect_err("no allowlist");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::IpcSend,
            ..
        }
    ));
    let err = rt.ipc_receive("other").expect_err("no allowlist");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::IpcReceive,
            ..
        }
    ));

    let err = rt.ipc_receive("peer").expect_err("empty");
    assert_eq!(err, SystemError::IpcQueueEmpty { service: "peer".to_string() });

    rt.ipc_send("worker", "peer", b"hello").expect("send");
    assert_eq!(rt.ipc_pending("peer").unwrap(), 1);
    let message = rt.ipc_receive("peer").expect("receive");
    assert_eq!(message.from, "worker");
    assert_eq!(message.to, "peer");
    assert_eq!(message.payload, b"hello");
    assert_eq!(rt.ipc_pending("peer").unwrap(), 0);

    let err = rt.ipc_send("worker", "ghost", b"x").expect_err("unknown receiver");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));
    let err = rt.ipc_send("ghost", "peer", b"x").expect_err("unallowlisted sender");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::IpcSend,
            ..
        }
    ));
    rt.allow_operation("ghost", Operation::IpcSend);
    let err = rt.ipc_send("ghost", "peer", b"x").expect_err("unknown sender");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));

    let too_big = vec![0u8; MAX_IPC_PAYLOAD_BYTES + 1];
    let err = rt.ipc_send("worker", "peer", &too_big).expect_err("too large");
    assert_eq!(
        err,
        SystemError::IpcPayloadTooLarge {
            bytes: MAX_IPC_PAYLOAD_BYTES + 1,
            limit: MAX_IPC_PAYLOAD_BYTES,
        }
    );
    // Queue bound: fill exactly MAX_IPC_QUEUE messages, next fails.
    for index in 0..MAX_IPC_QUEUE {
        rt.ipc_send("worker", "peer", &[index as u8]).expect("queued");
    }
    let err = rt.ipc_send("worker", "peer", b"overflow").expect_err("queue full");
    assert_eq!(err, SystemError::IpcQueueFull { service: "peer".to_string() });
    assert_eq!(rt.ipc_pending("peer").unwrap(), MAX_IPC_QUEUE);
    let first = rt.ipc_receive("peer").expect("pop");
    assert_eq!(first.payload, vec![0]);
}

#[test]
fn capability_edge_cases_and_unknown_services() {
    let mut rt = runtime();
    let err = rt
        .request_capability("worker", Capability::WriteStorage)
        .expect_err("unregistered");
    assert_eq!(err, SystemError::UnknownService("worker".to_string()));

    register(&mut rt, "worker").expect("worker");
    rt.request_capability("worker", Capability::WriteStorage)
        .expect("request");
    // Duplicate requests collapse to one pending request.
    rt.request_capability("worker", Capability::WriteStorage)
        .expect("request again");
    rt.grant_capability("controller", "worker", Capability::WriteStorage)
        .expect("grant");
    let err = rt
        .grant_capability("controller", "worker", Capability::WriteStorage)
        .expect_err("second grant has no pending request");
    assert!(matches!(err, SystemError::CapabilityNotRequested { .. }));
    assert!(
        rt.capability_set("worker")
            .unwrap()
            .contains(Capability::WriteStorage)
    );
    // Requesting an already granted capability is idempotent.
    rt.request_capability("worker", Capability::WriteStorage)
        .expect("already granted");

    let err = rt.grant_capability("controller", "ghost", Capability::WriteStorage);
    assert_eq!(err.unwrap_err(), SystemError::UnknownService("ghost".to_string()));
    let err = rt
        .revoke_capability("worker", "peer", Capability::WriteStorage)
        .unwrap_err();
    assert!(matches!(err, SystemError::PolicyDenied { .. }));
    let err = rt.capability_set("ghost").expect_err("unknown");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));
}

#[test]
fn audit_sequence_and_bounded_retention() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("worker");
    let requests = (MAX_AUDIT_ENTRIES as u64) + 8;
    for _ in 0..requests {
        rt.request_capability("worker", Capability::ReadStorage)
            .expect("request");
    }
    let total = requests + 1; // registration + requests
    assert_eq!(rt.audit_dropped(), total - MAX_AUDIT_ENTRIES as u64);
    let entries = rt.audit_entries();
    assert_eq!(entries.len(), MAX_AUDIT_ENTRIES);
    assert_eq!(entries.first().unwrap().seq, total - MAX_AUDIT_ENTRIES as u64 + 1);
    assert_eq!(entries.last().unwrap().seq, total);
    assert_eq!(rt.last_audit().unwrap().seq, total);
    assert!(entries.windows(2).all(|pair| pair[1].seq == pair[0].seq + 1));
    assert_eq!(entries.last().unwrap().action, "capability.request");
    assert_eq!(entries.last().unwrap().outcome, AuditOutcome::Allowed);
    assert_eq!(entries.last().unwrap().code, "ok");
}

#[test]
fn blood_policy_source_is_applied_and_parse_errors_typed() {
    let source = "\
blood 1
kind kernel
system \"Alphex OS\"
capability grant alphex-init manage-services
";
    let mut rt = SystemRuntime::from_blood_source(source).expect("parse kernel policy");
    rt.register_service("alphex-init", ServiceSpec::new("worker"), budget(64))
        .expect("granted manage-services");
    let err = rt
        .register_service("worker", ServiceSpec::new("peer"), budget(64))
        .expect_err("no grant");
    assert!(matches!(err, SystemError::PolicyDenied { .. }));

    let err = SystemRuntime::from_blood_source("not a blood policy").expect_err("parse error");
    assert!(matches!(err, SystemError::PolicyParse(_)));
}

#[test]
fn actor_name_validation_helper_and_operation_labels() {
    assert!(valid_actor_name("worker-1"));
    assert!(!valid_actor_name("bad name"));
    assert_eq!(Operation::ServiceRegister.as_str(), "service-register");
    assert_eq!(Operation::IpcSend.to_string(), "ipc-send");
    for capability in all_capabilities() {
        let name = capability_name(capability);
        assert_eq!(policy::capability_from_name(name), Some(capability));
        assert!(policy::operation_action(Operation::NetworkPeer).is_some());
    }
    assert!(policy::operation_action(Operation::IpcSend).is_none());
    assert!(policy::operation_action(Operation::IpcReceive).is_none());
    assert_eq!(policy::capability_from_name("nope"), None);
}

#[test]
fn dependency_capabilities_use_each_services_own_grants() {
    let mut policy = policy();
    policy
        .allow_action("db", ActionKind::SpawnTask)
        .allow_action("db", ActionKind::ReadStorage);
    let mut rt = SystemRuntime::with_policy(policy);
    let db = ServiceSpec::new("db").with_capability("write-storage");
    rt.register_service("controller", db, budget(64))
        .expect("register db");
    let api = ServiceSpec::new("api")
        .with_dependency("db")
        .with_capability("read-storage");
    rt.register_service("controller", api, budget(64))
        .expect("register api");

    // Request and grant both capabilities to api. The dependent's
    // write-storage grant must not authorize db's own requirement.
    rt.request_capability("api", Capability::ReadStorage)
        .expect("request read-storage");
    rt.request_capability("api", Capability::WriteStorage)
        .expect("request write-storage");
    rt.grant_capability("controller", "api", Capability::ReadStorage)
        .expect("grant read-storage");
    rt.grant_capability("controller", "api", Capability::WriteStorage)
        .expect("grant write-storage");

    let err = rt.start_service("controller", "api").expect_err("db lacks grant");
    assert!(matches!(
        err,
        SystemError::Init(InitError::CapabilityDenied { ref service, ref capability })
            if service == "db" && capability == "write-storage"
    ));
    assert_eq!(rt.service_state("db").unwrap(), ServiceState::Stopped);
    assert_eq!(rt.service_state("api").unwrap(), ServiceState::Stopped);

    // Once db holds its own grant, api's grant is not needed to authorize db
    // and the dependency chain starts.
    rt.request_capability("db", Capability::WriteStorage)
        .expect("db request");
    rt.grant_capability("controller", "db", Capability::WriteStorage)
        .expect("db grant");
    // The dependent's extra grant is also unnecessary: db starts on its own.
    rt.revoke_capability("controller", "api", Capability::WriteStorage)
        .expect("revoke api extra grant");
    rt.start_service("controller", "api").expect("start api and db");
    assert_eq!(rt.service_state("db").unwrap(), ServiceState::Running);
    assert_eq!(rt.service_state("api").unwrap(), ServiceState::Running);
}

#[test]
fn process_spawn_allocates_monotonic_pids_and_distinct_address_spaces() {
    let mut table = ProcessTable::new();
    assert!(table.is_empty());
    assert_eq!(table.capacity(), MAX_PROCESSES);
    let first = table.spawn(None, "init").expect("spawn first");
    let second = table.spawn(Some(first), "worker").expect("spawn second");
    let third = table.spawn(None, "logger").expect("spawn third");
    assert_eq!((first, second, third), (1, 2, 3));
    assert_eq!(table.len(), 3);
    assert!(!table.is_full());
    let first_process = table.process(first).expect("first entry");
    let second_process = table.process(second).expect("second entry");
    let third_process = table.process(third).expect("third entry");
    assert_eq!(first_process.parent, None);
    assert_eq!(second_process.parent, Some(first));
    assert_eq!(third_process.parent, None);
    for process in [first_process, second_process, third_process] {
        assert_eq!(process.state, ProcessState::Ready);
        assert_eq!(process.exit_code, None);
        assert_eq!(process.scheduled_count, 0);
    }
    assert_eq!(first_process.address_space, 1);
    assert_eq!(second_process.address_space, 2);
    assert_eq!(third_process.address_space, 3);
    assert!(first_process.address_space != second_process.address_space);
    assert!(second_process.address_space != third_process.address_space);
    assert!(first_process.address_space != third_process.address_space);
    assert_eq!(table.children(first), vec![second]);
    assert_eq!(table.ready_pids(), vec![1, 2, 3]);
    assert_eq!(table.running(), None);
}

#[test]
fn process_spawn_rejects_bad_names_duplicates_and_bad_parents() {
    let mut table = ProcessTable::new();
    for bad in ["", "bad name", "bad/name", "bad!", "ümlaut"] {
        let err = table.spawn(None, bad).expect_err("invalid name");
        assert!(
            matches!(err, SystemError::InvalidProcessName(ref name) if name == bad),
            "unexpected error for {bad:?}: {err:?}"
        );
    }
    let too_long = "a".repeat(MAX_PROCESS_NAME_BYTES + 1);
    assert!(matches!(
        table.spawn(None, &too_long),
        Err(SystemError::InvalidProcessName(_))
    ));
    let max_len = "b".repeat(MAX_PROCESS_NAME_BYTES);
    assert_eq!(table.spawn(None, &max_len).expect("max length name"), 1);

    let err = table.spawn(None, &max_len).expect_err("duplicate name");
    assert_eq!(err, SystemError::DuplicateProcessName(max_len));

    let err = table.spawn(Some(0), "child").expect_err("pid 0 parent");
    assert_eq!(err, SystemError::InvalidPid(0));
    let err = table.spawn(Some(99), "child").expect_err("unknown parent");
    assert_eq!(err, SystemError::UnknownProcess(99));
    assert_eq!(table.len(), 1);

    let child = table.spawn(Some(1), "child.1").expect("valid child");
    assert_eq!(child, 2);
    assert_eq!(table.process(child).unwrap().parent, Some(1));
}

#[test]
fn process_table_capacity_is_bounded_and_pids_are_never_reused() {
    let mut table = ProcessTable::new();
    for index in 0..MAX_PROCESSES {
        let pid = table
            .spawn(None, &format!("p{index}"))
            .expect("spawn within capacity");
        assert_eq!(pid as usize, index + 1);
    }
    assert!(table.is_full());
    assert_eq!(table.len(), MAX_PROCESSES);
    let err = table.spawn(None, "overflow").expect_err("capacity bound");
    assert_eq!(
        err,
        SystemError::ProcessTableFull {
            limit: MAX_PROCESSES
        }
    );
    assert_eq!(table.len(), MAX_PROCESSES);

    assert_eq!(table.schedule_next(), Some(1));
    table.exit(7).expect("exit running process");
    assert_eq!(
        table.wait(1),
        Some(ExitStatus {
            pid: 1,
            code: 7
        })
    );
    assert_eq!(table.len(), MAX_PROCESSES - 1);

    let reused_slot = table.spawn(None, "p16").expect("slot freed after reap");
    assert_eq!(reused_slot, (MAX_PROCESSES as u32) + 1);
    assert_eq!(table.process(reused_slot).unwrap().address_space, 17);
    assert_eq!(table.len(), MAX_PROCESSES);
    assert!(matches!(
        table.spawn(None, "p17"),
        Err(SystemError::ProcessTableFull { .. })
    ));
}

#[test]
fn process_round_robin_yield_among_three_processes() {
    let mut table = ProcessTable::new();
    for name in ["a", "b", "c"] {
        table.spawn(None, name).expect("spawn");
    }
    assert_eq!(table.yield_now(), None);
    assert_eq!(table.schedule_next(), Some(1));
    assert_eq!(table.running(), Some(1));
    assert_eq!(table.yield_now(), Some(2));
    assert_eq!(table.running(), Some(2));
    assert_eq!(table.yield_now(), Some(3));
    assert_eq!(table.running(), Some(3));
    assert_eq!(table.yield_now(), Some(1));
    assert_eq!(table.running(), Some(1));
    assert_eq!(table.yield_now(), Some(2));
    assert_eq!(table.running(), Some(2));
    assert_eq!(table.ready_pids(), vec![1, 3]);
    assert_eq!(table.process(1).unwrap().scheduled_count, 2);
    assert_eq!(table.process(2).unwrap().scheduled_count, 2);
    assert_eq!(table.process(3).unwrap().scheduled_count, 1);
    assert_eq!(table.process(1).unwrap().state, ProcessState::Ready);
    assert_eq!(table.process(2).unwrap().state, ProcessState::Running);
    assert_eq!(table.process(3).unwrap().state, ProcessState::Ready);
}

#[test]
fn process_exit_wait_reaps_and_reports_status() {
    let mut table = ProcessTable::new();
    let pid = table.spawn(None, "solo").expect("spawn");
    assert!(matches!(
        table.exit(1),
        Err(SystemError::NoRunningProcess)
    ));
    assert_eq!(table.wait(pid), None);
    assert_eq!(table.schedule_next(), Some(pid));
    table.exit(42).expect("exit running");
    assert_eq!(table.running(), None);
    let entry = table.process(pid).expect("zombie retained until wait");
    assert_eq!(entry.state, ProcessState::Exited);
    assert_eq!(entry.exit_code, Some(42));
    assert_eq!(
        table.wait(pid),
        Some(ExitStatus {
            pid,
            code: 42
        })
    );
    assert_eq!(table.process(pid), None);
    assert_eq!(table.wait(pid), None);
    assert_eq!(table.yield_now(), None);
    assert_eq!(table.schedule_next(), None);
    assert!(matches!(
        table.exit(0),
        Err(SystemError::NoRunningProcess)
    ));

    // Exiting an already exited process is an invalid transition.
    let second = table.spawn(None, "second").expect("spawn second");
    table.exit_pid(second, 1).expect("exit ready process");
    let err = table.exit_pid(second, 2).expect_err("double exit");
    assert_eq!(
        err,
        SystemError::InvalidProcessTransition {
            pid: second,
            state: "exited",
            action: "exit",
        }
    );
    assert_eq!(
        table.wait(second),
        Some(ExitStatus {
            pid: second,
            code: 1
        })
    );
    assert!(matches!(
        table.exit_pid(second, 3),
        Err(SystemError::UnknownProcess(id)) if id == second
    ));
    assert_eq!(table.wait(0), None);
    assert_eq!(table.exit_pid(0, 0), Err(SystemError::InvalidPid(0)));
}

#[test]
fn process_parent_child_wait_reaps_only_matching_child() {
    let mut table = ProcessTable::new();
    let parent = table.spawn(None, "parent").expect("spawn parent");
    let child = table.spawn(Some(parent), "child").expect("spawn child");
    let sibling = table.spawn(Some(parent), "sibling").expect("spawn sibling");
    assert_eq!(table.children(parent), vec![child, sibling]);
    assert_eq!(table.children(0), Vec::<u32>::new());

    assert_eq!(table.schedule_next(), Some(parent));
    table.exit_pid(child, 9).expect("exit child");
    // Wrong parent cannot reap the child.
    assert_eq!(table.wait_child(sibling, child), None);
    assert!(table.process(child).is_some());
    assert_eq!(
        table.wait_child(parent, child),
        Some(ExitStatus { pid: child, code: 9 })
    );
    assert_eq!(table.wait_child(parent, child), None);
    assert_eq!(table.children(parent), vec![sibling]);

    table.exit_pid(parent, 0).expect("exit parent");
    let err = table
        .spawn(Some(parent), "late-child")
        .expect_err("exited parent cannot spawn");
    assert_eq!(
        err,
        SystemError::InvalidProcessTransition {
            pid: parent,
            state: "exited",
            action: "spawn-child",
        }
    );
    assert_eq!(
        table.wait(parent),
        Some(ExitStatus { pid: parent, code: 0 })
    );
}

#[test]
fn process_invalid_pids_and_stale_transitions_do_not_panic() {
    let mut table = ProcessTable::new();
    assert_eq!(table.yield_now(), None);
    assert_eq!(table.schedule_next(), None);
    assert_eq!(table.exit(1), Err(SystemError::NoRunningProcess));
    assert_eq!(table.wait(5), None);
    assert_eq!(table.wait(0), None);
    assert_eq!(table.exit_pid(0, 0), Err(SystemError::InvalidPid(0)));
    assert_eq!(table.exit_pid(9, 0), Err(SystemError::UnknownProcess(9)));
    assert_eq!(
        table.spawn(Some(0), "zero-parent"),
        Err(SystemError::InvalidPid(0))
    );
    assert_eq!(
        table.spawn(Some(7), "missing-parent"),
        Err(SystemError::UnknownProcess(7))
    );

    let pid = table.spawn(None, "stale").expect("spawn");
    table.exit_pid(pid, 3).expect("exit");
    assert_eq!(
        table.wait(pid),
        Some(ExitStatus { pid, code: 3 })
    );
    assert_eq!(table.exit_pid(pid, 4), Err(SystemError::UnknownProcess(pid)));
    assert_eq!(table.wait(pid), None);
    assert_eq!(table.process(0), None);
    assert_eq!(table.process(pid), None);
    assert_eq!(table.children(0), Vec::<u32>::new());
}

#[test]
fn process_event_history_is_bounded_and_ordered() {
    let mut table = ProcessTable::new();
    let pid = table.spawn(None, "spin").expect("spawn");
    assert_eq!(
        table.events(),
        vec![ProcessEvent {
            seq: 1,
            pid,
            kind: ProcessEventKind::Spawned,
        }]
    );
    assert_eq!(table.schedule_next(), Some(pid));
    for _ in 0..300 {
        assert_eq!(table.yield_now(), Some(pid));
    }
    // spawn (1) + initial schedule (1) + 300 yields * (yielded + scheduled)
    let total = 1 + 1 + 300 * 2;
    let events = table.events();
    assert_eq!(events.len(), MAX_PROCESS_EVENTS);
    assert_eq!(table.events_dropped(), (total - MAX_PROCESS_EVENTS) as u64);
    assert_eq!(events.first().unwrap().seq, (total - MAX_PROCESS_EVENTS + 1) as u64);
    assert_eq!(events.last().unwrap().seq, total as u64);
    assert!(events.windows(2).all(|pair| pair[1].seq == pair[0].seq + 1));
    assert!(events.iter().all(|event| event.pid == pid));
    assert_eq!(events.last().unwrap().kind, ProcessEventKind::Scheduled);
    assert_eq!(events[0].kind, ProcessEventKind::Yielded);
    assert!(events.iter().all(|event| matches!(
        event.kind,
        ProcessEventKind::Yielded | ProcessEventKind::Scheduled
    )));
}

#[test]
fn runtime_process_spawn_is_policy_gated_and_audited() {
    let mut denied = SystemRuntime::new();
    let err = denied
        .spawn_process("worker", None, "proc")
        .expect_err("empty policy denies spawn");
    match err {
        SystemError::PolicyDenied {
            actor,
            operation,
            reason,
        } => {
            assert_eq!(actor, "worker");
            assert_eq!(operation, Operation::ProcessSpawn);
            assert!(reason.contains("spawn-task"), "reason: {reason}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(denied.process_table().is_empty());
    let record = denied.last_audit().expect("audit");
    assert_eq!(record.action, "process.spawn");
    assert_eq!(record.target, "proc");
    assert_eq!(record.outcome, AuditOutcome::Denied);
    assert_eq!(record.code, "policy-denied");
    assert!(matches!(
        denied.schedule_process("worker"),
        Err(SystemError::PolicyDenied {
            operation: Operation::ProcessSchedule,
            ..
        })
    ));
    assert!(matches!(
        denied.yield_process("worker"),
        Err(SystemError::PolicyDenied {
            operation: Operation::ProcessSchedule,
            ..
        })
    ));
    assert!(matches!(
        denied.exit_process("worker", 0),
        Err(SystemError::PolicyDenied {
            operation: Operation::ProcessExit,
            ..
        })
    ));
    assert!(matches!(
        denied.wait_process("worker", 1),
        Err(SystemError::PolicyDenied {
            operation: Operation::ProcessWait,
            ..
        })
    ));
    assert_eq!(Operation::ProcessSpawn.as_str(), "process-spawn");
    assert_eq!(
        policy::operation_action(Operation::ProcessSpawn),
        Some(ActionKind::SpawnTask)
    );

    let mut rt = runtime();
    let err = rt
        .spawn_process("peer", None, "proc")
        .expect_err("peer lacks spawn-task policy");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::ProcessSpawn,
            ..
        }
    ));
    assert!(rt.process_table().is_empty());
    let pid = rt
        .spawn_process("worker", None, "proc")
        .expect("worker has spawn-task policy");
    assert_eq!(pid, 1);
    assert_eq!(rt.process(pid).unwrap().name, "proc");
    let record = rt.last_audit().expect("audit");
    assert_eq!(record.action, "process.spawn");
    assert_eq!(record.target, "proc");
    assert_eq!(record.outcome, AuditOutcome::Allowed);
    assert_eq!(record.code, "ok");
}

#[test]
fn runtime_process_scheduler_lifecycle_and_audit() {
    let mut rt = runtime();
    let a = rt.spawn_process("worker", None, "a").expect("spawn a");
    let b = rt.spawn_process("worker", None, "b").expect("spawn b");
    let c = rt.spawn_process("worker", None, "c").expect("spawn c");
    assert_eq!((a, b, c), (1, 2, 3));
    assert_eq!(rt.schedule_process("worker").unwrap(), Some(1));
    assert_eq!(rt.yield_process("worker").unwrap(), Some(2));
    rt.exit_process("worker", 5).expect("exit running b");
    assert_eq!(
        rt.wait_process("worker", b).unwrap(),
        Some(ExitStatus { pid: b, code: 5 })
    );
    assert_eq!(rt.wait_process("worker", b).unwrap(), None);
    assert_eq!(rt.process_table().len(), 2);
    assert_eq!(rt.process(b), None);
    assert_eq!(rt.process_table().running(), None);

    assert_eq!(rt.schedule_process("worker").unwrap(), Some(3));
    rt.exit_process_pid("worker", c, 7)
        .expect("exit ready c");
    assert_eq!(
        rt.wait_process("worker", c).unwrap(),
        Some(ExitStatus { pid: c, code: 7 })
    );
    assert_eq!(rt.process_table().len(), 1);
    assert_eq!(rt.process(a).unwrap().state, ProcessState::Ready);

    let entries = rt.audit_entries();
    assert_eq!(entries.len(), 11);
    let actions: Vec<&str> = entries.iter().map(|record| record.action).collect();
    assert_eq!(
        actions,
        vec![
            "process.spawn",
            "process.spawn",
            "process.spawn",
            "process.schedule",
            "process.yield",
            "process.exit",
            "process.wait",
            "process.wait",
            "process.schedule",
            "process.exit",
            "process.wait",
        ]
    );
    assert!(entries.iter().all(|record| record.outcome == AuditOutcome::Allowed));
    let last = rt.last_audit().unwrap();
    assert_eq!(last.action, "process.wait");
    assert_eq!(last.target, c.to_string());
    assert_eq!(last.code, "ok");
}

#[test]
fn runtime_process_audit_and_event_history_are_bounded() {
    let mut rt = runtime();
    let pid = rt
        .spawn_process("worker", None, "looper")
        .expect("spawn");
    assert_eq!(rt.schedule_process("worker").unwrap(), Some(pid));
    for _ in 0..600 {
        assert_eq!(rt.yield_process("worker").unwrap(), Some(pid));
    }
    let total_audit = 1 + 1 + 600;
    assert_eq!(rt.audit_entries().len(), MAX_AUDIT_ENTRIES);
    assert_eq!(
        rt.audit_dropped(),
        (total_audit - MAX_AUDIT_ENTRIES) as u64
    );
    let last = rt.last_audit().unwrap();
    assert_eq!(last.seq, total_audit as u64);
    assert_eq!(last.action, "process.yield");
    assert_eq!(last.outcome, AuditOutcome::Allowed);

    let total_events = 1 + 1 + 600 * 2;
    let table = rt.process_table();
    assert_eq!(table.events().len(), MAX_PROCESS_EVENTS);
    assert_eq!(
        table.events_dropped(),
        (total_events - MAX_PROCESS_EVENTS) as u64
    );
    assert_eq!(table.events().last().unwrap().seq, total_events as u64);
}

#[test]
fn runtime_existing_supervisor_flows_remain_unaffected() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("register worker");
    register(&mut rt, "peer").expect("register peer");
    rt.start_service("controller", "worker").expect("start worker");
    assert_eq!(rt.service_state("worker").unwrap(), ServiceState::Running);

    let pid = rt
        .spawn_process("worker", None, "helper")
        .expect("spawn helper");
    assert_eq!(rt.service_state("worker").unwrap(), ServiceState::Running);
    rt.fs_write_file("worker", "f", b"ok").expect("write");
    assert_eq!(rt.fs_read_file("worker", "f").unwrap(), b"ok");
    rt.ipc_send("worker", "peer", b"m").expect("send");
    assert_eq!(rt.ipc_receive("peer").expect("recv").payload, b"m");

    rt.stop_service("controller", "worker").expect("stop worker");
    assert_eq!(rt.service_state("worker").unwrap(), ServiceState::Stopped);
    // The process table is independent from service lifecycle.
    assert_eq!(rt.process(pid).unwrap().state, ProcessState::Ready);
    assert_eq!(rt.process_table().len(), 1);

    let entries = rt.audit_entries();
    for action in [
        "service.register",
        "service.start",
        "process.spawn",
        "fs.write",
        "fs.read",
        "ipc.send",
        "ipc.receive",
        "service.stop",
    ] {
        assert!(
            entries.iter().any(|record| record.action == action),
            "missing audit action {action}"
        );
    }
    assert_eq!(rt.audit_dropped(), 0);
}

#[test]
fn process_wait_child_status_fails_closed_for_bad_targets() {
    let mut table = ProcessTable::new();
    let parent = table.spawn(None, "parent").expect("spawn parent");
    let child = table.spawn(Some(parent), "child").expect("spawn child");
    let other_parent = table.spawn(None, "other-parent").expect("spawn other");
    let other_child = table
        .spawn(Some(other_parent), "other-child")
        .expect("spawn other child");

    assert_eq!(
        table.wait_child_status(0, child, true),
        Err(SystemError::InvalidPid(0))
    );
    assert_eq!(
        table.wait_child_status(99, child, true),
        Err(SystemError::UnknownProcess(99))
    );
    assert_eq!(
        table.wait_child_status(parent, 99, true),
        Err(SystemError::UnknownProcess(99))
    );
    assert!(matches!(
        table.wait_child_status(parent, parent, true),
        Err(SystemError::NotChild { .. })
    ));

    table.exit_pid(other_child, 4).expect("exit other child");
    assert_eq!(
        table.wait_child_status(parent, other_child, true),
        Err(SystemError::NotChild {
            parent,
            pid: other_child,
        })
    );
    assert!(table.process(other_child).is_some());

    assert_eq!(
        table.wait_child_status(parent, child, true),
        Err(SystemError::WaitWouldBlock { pid: child })
    );
    assert_eq!(
        table.wait_child_status(parent, child, false),
        Err(SystemError::WaitWouldBlock { pid: child })
    );
    assert_eq!(table.wait_child_status(parent, 0, true), Ok(None));
    assert_eq!(
        table.wait_child_status(parent, 0, false),
        Err(SystemError::WaitWouldBlock { pid: 0 })
    );
    assert!(table.process(child).is_some());
}

#[test]
fn process_wait_child_status_reaps_zombie_and_reclaims_frames() {
    let mut table = ProcessTable::new();
    let parent = table.spawn(None, "parent").expect("spawn parent");
    let first = table.spawn(Some(parent), "first").expect("spawn first");
    let second = table.spawn(Some(parent), "second").expect("spawn second");

    assert_eq!(table.allocate_frames(first, 4), Ok(4));
    assert_eq!(table.allocate_frames(second, 2), Ok(2));
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES - 6);

    table.exit_pid(second, 11).expect("exit second");
    let zombie = table.process(second).expect("zombie retained");
    assert_eq!(zombie.state, ProcessState::Exited);
    assert_eq!(zombie.exit_code, Some(11));
    assert_eq!(zombie.frames_allocated, 0);
    assert_eq!(zombie.frames_reclaimed, 2);
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES - 4);
    assert_eq!(table.reclaimed_frames(), 2);

    assert_eq!(
        table.wait_child_status(parent, second, true),
        Ok(Some(ExitStatus {
            pid: second,
            code: 11
        }))
    );
    assert_eq!(table.process(second), None);
    assert_eq!(table.len(), 2);
    assert_eq!(
        table.events().last().map(|event| event.kind),
        Some(ProcessEventKind::Reaped)
    );
    assert_eq!(
        table.wait_child_status(parent, second, true),
        Err(SystemError::UnknownProcess(second))
    );

    table.exit_pid(first, 5).expect("exit first");
    assert_eq!(
        table.wait_child_status(parent, 0, true),
        Ok(Some(ExitStatus { pid: first, code: 5 }))
    );
    assert_eq!(table.process(first), None);
    assert_eq!(table.len(), 1);
    assert_eq!(table.reclaimed_frames(), 6);
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES);
}

#[test]
fn process_wait_any_child_is_lowest_pid_deterministic() {
    let mut table = ProcessTable::new();
    let parent = table.spawn(None, "parent").expect("spawn parent");
    let other_parent = table.spawn(None, "other").expect("spawn other");
    let low = table.spawn(Some(parent), "low").expect("spawn low");
    let middle = table.spawn(Some(parent), "middle").expect("spawn middle");
    let high = table.spawn(Some(parent), "high").expect("spawn high");
    let foreign = table
        .spawn(Some(other_parent), "foreign")
        .expect("spawn foreign");

    table.exit_pid(high, 30).expect("exit high");
    table.exit_pid(low, 10).expect("exit low");
    table.exit_pid(foreign, 99).expect("exit foreign");

    assert_eq!(
        table.wait_child_status(parent, 0, true),
        Ok(Some(ExitStatus { pid: low, code: 10 }))
    );
    assert_eq!(
        table.wait_child_status(parent, 0, true),
        Ok(Some(ExitStatus { pid: high, code: 30 }))
    );
    // `middle` is still live, and `foreign` belongs to another parent.
    assert_eq!(table.wait_child_status(parent, 0, true), Ok(None));
    assert_eq!(
        table.wait_child_status(parent, 0, false),
        Err(SystemError::WaitWouldBlock { pid: 0 })
    );
    assert!(table.process(middle).is_some());
    assert!(table.process(foreign).is_some());

    table.exit_pid(middle, 20).expect("exit middle");
    assert_eq!(
        table.wait_child_status(parent, 0, true),
        Ok(Some(ExitStatus {
            pid: middle,
            code: 20
        }))
    );
    assert_eq!(table.wait_child_status(parent, 0, true), Ok(None));
    assert_eq!(table.children(parent), Vec::<u32>::new());
    assert_eq!(table.wait(foreign), Some(ExitStatus { pid: foreign, code: 99 }));
}

#[test]
fn process_frame_accounting_and_reclaim_is_idempotent() {
    let mut table = ProcessTable::new();
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES);
    assert_eq!(table.frames_in_use(), 0);
    assert_eq!(table.reclaimed_frames(), 0);

    let pid = table.spawn(None, "worker").expect("spawn");
    assert_eq!(table.process(pid).unwrap().frames_allocated, 0);
    assert_eq!(table.process(pid).unwrap().frames_reclaimed, 0);
    assert_eq!(table.allocate_frames(pid, 5), Ok(5));
    assert_eq!(table.allocate_frames(pid, 0), Ok(5));
    assert_eq!(table.process(pid).unwrap().frames_allocated, 5);
    assert_eq!(table.frames_in_use(), 5);
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES - 5);

    assert_eq!(table.reclaim_frames(pid), 5);
    assert_eq!(table.reclaim_frames(pid), 0);
    let entry = table.process(pid).unwrap();
    assert_eq!(entry.frames_allocated, 0);
    assert_eq!(entry.frames_reclaimed, 5);
    assert_eq!(table.frames_in_use(), 0);
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES);
    assert_eq!(table.reclaimed_frames(), 5);
    assert_eq!(
        table.events().last().map(|event| event.kind),
        Some(ProcessEventKind::FramesReclaimed)
    );

    assert_eq!(table.allocate_frames(pid, 3), Ok(3));
    table.exit_pid(pid, 9).expect("exit");
    let zombie = table.process(pid).expect("zombie");
    assert_eq!(zombie.frames_allocated, 0);
    assert_eq!(zombie.frames_reclaimed, 8);
    assert_eq!(table.reclaimed_frames(), 8);
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES);

    assert_eq!(table.wait(pid), Some(ExitStatus { pid, code: 9 }));
    assert_eq!(table.reclaimed_frames(), 8);
    assert_eq!(table.reclaim_frames(pid), 0);
    assert_eq!(table.reclaimed_frames(), 8);

    let live = table.spawn(None, "live").expect("spawn live");
    assert_eq!(table.allocate_frames(live, 7), Ok(7));
    assert_eq!(table.reclaim_frames(live), 7);
    assert_eq!(table.reclaim_frames(live), 0);
    table.exit_pid(live, 0).expect("exit live");
    assert_eq!(table.wait(live), Some(ExitStatus { pid: live, code: 0 }));
    assert_eq!(table.reclaimed_frames(), 15);
    assert_eq!(table.free_frame_count(), MAX_TOTAL_FRAMES);
    assert_eq!(table.reclaim_frames(0), 0);
}

#[test]
fn process_frame_allocation_bounds_and_invalid_targets() {
    let mut table = ProcessTable::new();
    assert_eq!(
        table.allocate_frames(0, 1),
        Err(SystemError::InvalidPid(0))
    );
    assert_eq!(
        table.allocate_frames(7, 1),
        Err(SystemError::UnknownProcess(7))
    );

    let first = table.spawn(None, "first").expect("spawn first");
    assert_eq!(
        table.allocate_frames(first, MAX_FRAMES_PER_PROCESS),
        Ok(MAX_FRAMES_PER_PROCESS)
    );
    assert_eq!(
        table.allocate_frames(first, 1),
        Err(SystemError::FrameAllocationExceeded {
            pid: first,
            requested: 1,
            available: 0,
        })
    );

    // Fill the shared frame pool with four full processes.
    let mut full = vec![first];
    for index in 1..4 {
        let pid = table
            .spawn(None, &format!("full{index}"))
            .expect("spawn full");
        assert_eq!(
            table.allocate_frames(pid, MAX_FRAMES_PER_PROCESS),
            Ok(MAX_FRAMES_PER_PROCESS)
        );
        full.push(pid);
    }
    assert_eq!(table.frames_in_use(), MAX_TOTAL_FRAMES);
    assert_eq!(table.free_frame_count(), 0);

    let spender = table.spawn(None, "spender").expect("spawn spender");
    assert_eq!(
        table.allocate_frames(spender, 1),
        Err(SystemError::FrameAllocationExceeded {
            pid: spender,
            requested: 1,
            available: 0,
        })
    );

    // Reclaim 64 frames, spend 60, then a fresh process only sees 4 free.
    assert_eq!(table.reclaim_frames(full[1]), MAX_FRAMES_PER_PROCESS);
    assert_eq!(table.allocate_frames(spender, 60), Ok(60));
    assert_eq!(table.free_frame_count(), 4);
    let late = table.spawn(None, "late").expect("spawn late");
    assert_eq!(
        table.allocate_frames(late, 5),
        Err(SystemError::FrameAllocationExceeded {
            pid: late,
            requested: 5,
            available: 4,
        })
    );
    assert_eq!(table.allocate_frames(late, 4), Ok(4));
    assert_eq!(table.free_frame_count(), 0);

    // Exited processes reject frame allocation and retain no frames.
    table.exit_pid(first, 1).expect("exit first");
    assert_eq!(
        table.allocate_frames(first, 1),
        Err(SystemError::InvalidProcessTransition {
            pid: first,
            state: "exited",
            action: "allocate-frames",
        })
    );
    assert_eq!(table.reclaim_frames(full[1]), 0);
    assert_eq!(
        table.process(first).map(|process| process.state),
        Some(ProcessState::Exited)
    );
    assert_eq!(table.reclaim_frames(first), 0);
}

#[test]
fn runtime_m8_parent_wait_reap_and_frame_audit() {
    let mut rt = runtime();
    let parent = rt.spawn_process("worker", None, "parent").expect("spawn parent");
    assert_eq!(rt.last_audit().unwrap().action, "process.spawn");
    let child = rt
        .spawn_process("worker", Some(parent), "child")
        .expect("spawn child");
    let spawned = rt.last_audit().unwrap();
    assert_eq!(spawned.action, "process.spawn-child");
    assert_eq!(spawned.target, "child");
    assert_eq!(spawned.outcome, AuditOutcome::Allowed);
    assert_eq!(rt.process(child).unwrap().parent, Some(parent));

    // New frame operations are policy-gated and audited on denial.
    assert!(matches!(
        rt.map_process_frames("peer", child, 2),
        Err(SystemError::PolicyDenied {
            operation: Operation::ProcessMap,
            ..
        })
    ));
    assert_eq!(rt.last_audit().unwrap().action, "process.map");
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Denied);
    assert!(matches!(
        rt.reclaim_process_frames("peer", child),
        Err(SystemError::PolicyDenied {
            operation: Operation::ProcessReclaim,
            ..
        })
    ));
    assert_eq!(rt.last_audit().unwrap().action, "process.reclaim");

    assert_eq!(rt.map_process_frames("worker", child, 5), Ok(5));
    assert_eq!(rt.last_audit().unwrap().action, "process.map");
    assert_eq!(rt.last_audit().unwrap().code, "ok");

    // Live child wait fails closed and is audited as a failed reap.
    assert_eq!(
        rt.wait_child_process("worker", parent, child, true),
        Err(SystemError::WaitWouldBlock { pid: child })
    );
    let wait = rt.last_audit().unwrap();
    assert_eq!(wait.action, "process.reap");
    assert_eq!(wait.target, child.to_string());
    assert_eq!(wait.outcome, AuditOutcome::Failed);
    assert_eq!(wait.code, "would-block");

    let stranger = rt.spawn_process("worker", None, "stranger").expect("spawn stranger");
    assert_eq!(
        rt.wait_child_process("worker", stranger, child, true),
        Err(SystemError::NotChild {
            parent: stranger,
            pid: child,
        })
    );
    assert_eq!(rt.last_audit().unwrap().code, "not-child");

    assert_eq!(rt.reclaim_process_frames("worker", child), Ok(5));
    let reclaimed = rt.last_audit().unwrap();
    assert_eq!(reclaimed.action, "process.reclaim");
    assert_eq!(reclaimed.target, child.to_string());
    assert_eq!(reclaimed.outcome, AuditOutcome::Allowed);
    assert_eq!(rt.reclaim_process_frames("worker", child), Ok(0));
    assert_eq!(rt.process(child).unwrap().frames_reclaimed, 5);

    assert_eq!(rt.map_process_frames("worker", child, 3), Ok(3));
    rt.exit_process_pid("worker", child, 17).expect("exit child");
    assert_eq!(rt.process(child).unwrap().frames_allocated, 0);
    assert_eq!(rt.process_table().reclaimed_frames(), 8);

    assert_eq!(
        rt.wait_child_process("worker", parent, 0, true)
            .expect("poll any child"),
        Some(ExitStatus {
            pid: child,
            code: 17
        })
    );
    let reap = rt.last_audit().unwrap();
    assert_eq!(reap.action, "process.reap");
    assert_eq!(reap.target, "any");
    assert_eq!(reap.outcome, AuditOutcome::Allowed);
    assert_eq!(reap.code, "ok");
    assert_eq!(rt.process(child), None);

    assert_eq!(rt.wait_child_process("worker", parent, 0, true), Ok(None));
    assert_eq!(
        rt.wait_child_process("worker", parent, 0, false),
        Err(SystemError::WaitWouldBlock { pid: 0 })
    );
    assert_eq!(
        rt.reclaim_process_frames("worker", 0),
        Err(SystemError::InvalidPid(0))
    );
    assert_eq!(
        rt.reclaim_process_frames("worker", child),
        Ok(0)
    );

    let events = rt.process_table().events();
    assert!(events.iter().any(|event| {
        event.pid == child && event.kind == ProcessEventKind::FramesReclaimed
    }));
    assert!(events
        .iter()
        .any(|event| event.pid == child && event.kind == ProcessEventKind::Reaped));

    let actions: Vec<&str> = rt
        .audit_entries()
        .into_iter()
        .map(|record| record.action)
        .collect();
    for action in [
        "process.spawn",
        "process.spawn-child",
        "process.map",
        "process.reclaim",
        "process.exit",
        "process.reap",
    ] {
        assert!(actions.contains(&action), "missing audit action {action}");
    }
}

#[test]
fn m8_state_labels_error_codes_and_policy_mapping() {
    assert_eq!(ProcessState::Exited.as_str(), "exited");
    assert_eq!(ProcessState::Reaped.as_str(), "reaped");
    assert!(ProcessState::Exited.is_terminal());
    assert!(ProcessState::Reaped.is_terminal());
    assert!(!ProcessState::Ready.is_terminal());
    assert!(!ProcessState::Running.is_terminal());
    assert_eq!(
        ProcessEventKind::FramesReclaimed.as_str(),
        "frames-reclaimed"
    );
    assert_eq!(Operation::ProcessMap.as_str(), "process-map");
    assert_eq!(Operation::ProcessReclaim.as_str(), "process-reclaim");
    assert_eq!(
        policy::operation_action(Operation::ProcessMap),
        Some(ActionKind::SpawnTask)
    );
    assert_eq!(
        policy::operation_action(Operation::ProcessReclaim),
        Some(ActionKind::SpawnTask)
    );
    assert_eq!(SystemError::NotChild { parent: 1, pid: 2 }.code(), "not-child");
    assert_eq!(SystemError::WaitWouldBlock { pid: 0 }.code(), "would-block");
    assert_eq!(
        SystemError::FrameAllocationExceeded {
            pid: 1,
            requested: 2,
            available: 1,
        }
        .code(),
        "frame-allocation-exceeded"
    );
}

fn start_pair(rt: &mut SystemRuntime) {
    register(rt, "worker").expect("register worker");
    register(rt, "peer").expect("register peer");
    rt.start_service("controller", "worker").expect("start worker");
    rt.start_service("controller", "peer").expect("start peer");
}

#[test]
fn ipc_endpoint_validates_and_displays_bounded_names() {
    let worker = IpcEndpoint::new("worker-1").expect("valid endpoint");
    assert_eq!(worker.as_str(), "worker-1");
    assert_eq!(worker.to_string(), "worker-1");
    assert_eq!(worker.clone(), IpcEndpoint::new("worker-1").unwrap());

    let long = "a".repeat(65);
    for bad in ["", "bad name", "-leading", ".dot", "slash/name", &long] {
        let err = IpcEndpoint::new(bad).expect_err("invalid endpoint");
        assert!(matches!(err, SystemError::InvalidIpcEndpoint(_)), "bad={bad:?} err={err:?}");
        assert_eq!(err.code(), "invalid-ipc-endpoint");
        // Invalid endpoint errors are bounded even for long input.
        assert!(err.to_string().len() < 256);
    }
}

#[test]
fn capability_query_is_policy_gated_audited_and_bounded() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("register worker");

    // Unauthorized actor learns nothing about target existence.
    let denied_known = rt
        .query_capabilities("peer", "worker")
        .expect_err("peer lacks manage-services");
    let denied_unknown = rt
        .query_capabilities("peer", "ghost")
        .expect_err("peer lacks manage-services");
    assert!(matches!(
        &denied_known,
        SystemError::PolicyDenied {
            operation: Operation::CapabilityQuery,
            ..
        }
    ));
    assert_eq!(denied_known, denied_unknown);
    let record = rt.last_audit().expect("audit");
    assert_eq!(record.action, "capability.query");
    assert_eq!(record.target, "ghost");
    assert_eq!(record.outcome, AuditOutcome::Denied);
    assert_eq!(record.code, "policy-denied");

    // Authorized query reports unknown targets explicitly.
    let err = rt
        .query_capabilities("controller", "ghost")
        .expect_err("unknown target");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Failed);
    assert_eq!(rt.last_audit().unwrap().action, "capability.query");

    let empty = rt
        .query_capabilities("controller", "worker")
        .expect("query empty");
    assert_eq!(empty.service, "worker");
    assert!(!empty.is_granted(Capability::ReadStorage));
    assert!(!empty.is_pending(Capability::ReadStorage));
    assert!(empty.granted_names().is_empty());
    assert!(empty.pending_names().is_empty());
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Allowed);
    assert_eq!(rt.last_audit().unwrap().code, "ok");

    // Request all capabilities (duplicates collapse) and verify the report
    // remains bounded to the fixed capability enum.
    for capability in all_capabilities() {
        rt.request_capability("worker", capability).expect("request");
        rt.request_capability("worker", capability).expect("dup request");
    }
    let pending = rt
        .query_capabilities("controller", "worker")
        .expect("query pending");
    assert_eq!(pending.pending_names().len(), MAX_CAPABILITY_QUERY_ENTRIES);
    assert!(pending.granted_names().is_empty());
    assert!(pending.pending_names().contains(&"write-storage"));

    rt.grant_capability("controller", "worker", Capability::ReadStorage)
        .expect("grant read-storage");
    let partial = rt
        .query_capabilities("controller", "worker")
        .expect("query partial");
    assert!(partial.is_granted(Capability::ReadStorage));
    assert!(!partial.is_pending(Capability::ReadStorage));
    assert_eq!(partial.granted_names(), vec!["read-storage"]);
    assert_eq!(
        partial.pending_names().len(),
        MAX_CAPABILITY_QUERY_ENTRIES - 1
    );
    assert_eq!(Operation::CapabilityQuery.as_str(), "capability-query");
    assert_eq!(
        policy::operation_action(Operation::CapabilityQuery),
        Some(ActionKind::ManageServices)
    );
}

#[test]
fn capability_grant_denies_privilege_escalation_and_keeps_pending() {
    let mut p = policy();
    p.allow_action("worker", ActionKind::ManageServices)
        .allow_action("peer", ActionKind::SpawnTask);
    let mut rt = SystemRuntime::with_policy(p);
    register(&mut rt, "worker").expect("register worker");
    register(&mut rt, "peer").expect("register peer");
    rt.request_capability("peer", Capability::WriteStorage)
        .expect("peer request");

    // Registered service worker lacks write-storage, so it cannot grant it.
    let err = rt
        .grant_capability("worker", "peer", Capability::WriteStorage)
        .expect_err("escalation denied");
    assert_eq!(
        err,
        SystemError::PrivilegeEscalation {
            actor: "worker".to_string(),
            service: "peer".to_string(),
            capability: Capability::WriteStorage,
        }
    );
    assert_eq!(err.code(), "privilege-escalation");
    let record = rt.last_audit().expect("audit");
    assert_eq!(record.action, "capability.grant");
    assert_eq!(record.target, "write-storage");
    assert_eq!(record.outcome, AuditOutcome::Denied);
    assert_eq!(record.code, "privilege-escalation");
    // Denial did not consume the pending request.
    let summary = rt
        .query_capabilities("controller", "peer")
        .expect("query peer");
    assert!(summary.is_pending(Capability::WriteStorage));
    assert!(!summary.is_granted(Capability::WriteStorage));

    // A service also cannot self-grant a right it does not hold.
    rt.request_capability("worker", Capability::Network)
        .expect("worker request network");
    let err = rt
        .grant_capability("worker", "worker", Capability::Network)
        .expect_err("self escalation denied");
    assert!(matches!(err, SystemError::PrivilegeEscalation { .. }));
    assert!(rt
        .query_capabilities("controller", "worker")
        .unwrap()
        .is_pending(Capability::Network));

    // Once worker holds write-storage, it may grant it to peer.
    rt.request_capability("worker", Capability::WriteStorage)
        .expect("worker request");
    rt.grant_capability("controller", "worker", Capability::WriteStorage)
        .expect("controller grant worker");
    rt.grant_capability("worker", "peer", Capability::WriteStorage)
        .expect("worker grant peer");
    assert_eq!(
        rt.last_audit().unwrap().action,
        "capability.grant"
    );
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Allowed);
    let peer = rt.query_capabilities("controller", "peer").unwrap();
    assert!(peer.is_granted(Capability::WriteStorage));
    assert!(!peer.is_pending(Capability::WriteStorage));
}

#[test]
fn capability_revoke_invalidates_granted_and_pending_rights() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("register worker");
    rt.request_capability("worker", Capability::WriteStorage)
        .expect("request write-storage");
    rt.grant_capability("controller", "worker", Capability::WriteStorage)
        .expect("grant write-storage");
    rt.request_capability("worker", Capability::ReadStorage)
        .expect("request read-storage");
    assert!(rt
        .capability_set("worker")
        .unwrap()
        .contains(Capability::WriteStorage));

    rt.revoke_capability("controller", "worker", Capability::WriteStorage)
        .expect("revoke granted");
    let record = rt.last_audit().expect("audit");
    assert_eq!(record.action, "capability.revoke");
    assert_eq!(record.target, "write-storage");
    let summary = rt.query_capabilities("controller", "worker").unwrap();
    assert!(!summary.is_granted(Capability::WriteStorage));
    assert!(summary.is_pending(Capability::ReadStorage));
    assert!(!rt
        .capability_set("worker")
        .unwrap()
        .contains(Capability::WriteStorage));

    // Revoking a pending-only capability cancels the request.
    rt.revoke_capability("controller", "worker", Capability::ReadStorage)
        .expect("revoke pending");
    let summary = rt.query_capabilities("controller", "worker").unwrap();
    assert!(!summary.is_pending(Capability::ReadStorage));
    // Idempotent revoke remains an allowed audited operation.
    rt.revoke_capability("controller", "worker", Capability::ReadStorage)
        .expect("idempotent revoke");
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Allowed);

    // The pending request was cancelled, so granting without re-request fails.
    let err = rt
        .grant_capability("controller", "worker", Capability::ReadStorage)
        .expect_err("request consumed by revoke");
    assert!(matches!(
        err,
        SystemError::CapabilityNotRequested { .. }
    ));
    rt.request_capability("worker", Capability::ReadStorage)
        .expect("re-request");
    rt.grant_capability("controller", "worker", Capability::ReadStorage)
        .expect("re-grant");

    // Unauthorized revoke and unknown target.
    let err = rt
        .revoke_capability("peer", "worker", Capability::ReadStorage)
        .expect_err("peer denied");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::CapabilityRevoke,
            ..
        }
    ));
    let err = rt
        .revoke_capability("controller", "ghost", Capability::ReadStorage)
        .expect_err("unknown service");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));
}

#[test]
fn ipc_typed_endpoints_require_running_services_and_audit() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("register worker");
    register(&mut rt, "peer").expect("register peer");
    let worker = IpcEndpoint::new("worker").unwrap();
    let peer = IpcEndpoint::new("peer").unwrap();

    // Registered but stopped sender fails explicitly.
    let err = rt
        .ipc_try_send(&worker, &peer, b"hi")
        .expect_err("stopped sender");
    assert_eq!(err, SystemError::ServiceNotRunning("worker".to_string()));
    let record = rt.last_audit().expect("audit");
    assert_eq!(record.action, "ipc.send");
    assert_eq!(record.target, "peer");
    assert_eq!(record.outcome, AuditOutcome::Failed);
    assert_eq!(record.code, "service-not-running");

    rt.start_service("controller", "worker").expect("start worker");
    // Running sender, stopped recipient.
    let err = rt
        .ipc_try_send(&worker, &peer, b"hi")
        .expect_err("stopped recipient");
    assert_eq!(err, SystemError::ServiceNotRunning("peer".to_string()));

    rt.start_service("controller", "peer").expect("start peer");
    let receipt = rt
        .ipc_try_send(&worker, &peer, b"hello")
        .expect("typed send");
    assert_eq!(
        receipt,
        IpcSendReceipt {
            from: "worker".to_string(),
            to: "peer".to_string(),
            bytes: 5,
            queued: 1,
        }
    );
    let record = rt.last_audit().unwrap();
    assert_eq!(record.action, "ipc.send");
    assert_eq!(record.outcome, AuditOutcome::Allowed);
    assert_eq!(record.code, "ok");

    assert_eq!(rt.ipc_poll_depth(&peer).expect("poll depth"), 1);
    assert_eq!(rt.last_audit().unwrap().action, "ipc.poll");
    let message = rt
        .ipc_try_recv(&peer)
        .expect("try recv")
        .expect("one message");
    assert_eq!(message.from, "worker");
    assert_eq!(message.to, "peer");
    assert_eq!(message.payload, b"hello");
    assert_eq!(rt.last_audit().unwrap().action, "ipc.try-recv");
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Allowed);
    // Explicit poll semantics: empty inbox is Ok(None), not an error.
    assert_eq!(rt.ipc_try_recv(&peer).expect("empty poll"), None);
    assert_eq!(rt.ipc_poll_depth(&peer).expect("poll empty"), 0);

    // Stopped recipient with a queued message still rejects receive.
    rt.ipc_try_send(&worker, &peer, b"queued").expect("send");
    rt.stop_service("controller", "peer").expect("stop peer");
    let err = rt.ipc_try_recv(&peer).expect_err("stopped receiver");
    assert_eq!(err, SystemError::ServiceNotRunning("peer".to_string()));
    assert_eq!(rt.ipc_poll_depth(&peer), Err(SystemError::ServiceNotRunning("peer".to_string())));
    rt.start_service("controller", "peer").expect("restart peer");
    assert_eq!(
        rt.ipc_try_recv(&peer)
            .expect("receive after restart")
            .expect("retained message")
            .payload,
        b"queued"
    );
}

#[test]
fn ipc_typed_endpoints_unknown_services_and_no_existence_oracle() {
    let mut rt = runtime();
    start_pair(&mut rt);
    register(&mut rt, "other").expect("register other");
    let worker = IpcEndpoint::new("worker").unwrap();
    let peer = IpcEndpoint::new("peer").unwrap();
    let ghost = IpcEndpoint::new("ghost").unwrap();
    let other = IpcEndpoint::new("other").unwrap();

    // Unallowlisted actor sees the same PolicyDenied for a real and a
    // non-existent recipient, so it cannot probe target existence.
    let denied_real = rt
        .ipc_try_send(&other, &peer, b"x")
        .expect_err("not allowlisted");
    let denied_ghost = rt
        .ipc_try_send(&other, &ghost, b"x")
        .expect_err("not allowlisted");
    assert_eq!(denied_real, denied_ghost);
    assert!(matches!(
        denied_real,
        SystemError::PolicyDenied {
            operation: Operation::IpcSend,
            ..
        }
    ));
    // Once allowlisted, the stopped/unregistered sender error is still
    // reported before the recipient target is inspected.
    rt.allow_operation("other", Operation::IpcSend);
    let err = rt
        .ipc_try_send(&other, &ghost, b"x")
        .expect_err("stopped sender checked before target");
    assert_eq!(err, SystemError::ServiceNotRunning("other".to_string()));

    // Running allowlisted sender gets explicit unknown/stopped errors.
    let err = rt
        .ipc_try_send(&worker, &ghost, b"x")
        .expect_err("unknown recipient");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));
    assert_eq!(rt.last_audit().unwrap().action, "ipc.send");
    assert_eq!(rt.last_audit().unwrap().target, "ghost");
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Failed);

    // Unallowlisted sender cannot probe unknown sender/receiver either.
    let err = rt
        .ipc_try_recv(&ghost)
        .expect_err("no receive allowlist");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::IpcReceive,
            ..
        }
    ));
    rt.allow_operation("ghost", Operation::IpcReceive);
    let err = rt.ipc_try_recv(&ghost).expect_err("unknown receiver");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));
    let err = rt.ipc_poll_depth(&ghost).expect_err("unknown poll");
    assert_eq!(err, SystemError::UnknownService("ghost".to_string()));
    assert_eq!(rt.last_audit().unwrap().action, "ipc.poll");
}

#[test]
fn ipc_typed_send_enforces_payload_and_queue_limits() {
    let mut rt = runtime();
    start_pair(&mut rt);
    let worker = IpcEndpoint::new("worker").unwrap();
    let peer = IpcEndpoint::new("peer").unwrap();

    let too_big = vec![0u8; MAX_IPC_PAYLOAD_BYTES + 1];
    let err = rt
        .ipc_try_send(&worker, &peer, &too_big)
        .expect_err("payload cap");
    assert_eq!(
        err,
        SystemError::IpcPayloadTooLarge {
            bytes: MAX_IPC_PAYLOAD_BYTES + 1,
            limit: MAX_IPC_PAYLOAD_BYTES,
        }
    );
    assert_eq!(rt.ipc_pending("peer").unwrap(), 0);
    assert_eq!(rt.last_audit().unwrap().outcome, AuditOutcome::Denied);
    assert_eq!(rt.last_audit().unwrap().code, "ipc-payload-too-large");

    let exact = vec![7u8; MAX_IPC_PAYLOAD_BYTES];
    let receipt = rt
        .ipc_try_send(&worker, &peer, &exact)
        .expect("exact payload accepted");
    assert_eq!(receipt.bytes, MAX_IPC_PAYLOAD_BYTES);
    assert_eq!(receipt.queued, 1);
    assert_eq!(
        rt.ipc_try_recv(&peer).unwrap().unwrap().payload.len(),
        MAX_IPC_PAYLOAD_BYTES
    );

    for index in 0..MAX_IPC_QUEUE {
        let receipt = rt
            .ipc_try_send(&worker, &peer, &[index as u8])
            .expect("queue slot");
        assert_eq!(receipt.queued, index + 1);
    }
    assert_eq!(rt.ipc_poll_depth(&peer).unwrap(), MAX_IPC_QUEUE);
    let err = rt
        .ipc_try_send(&worker, &peer, b"overflow")
        .expect_err("queue full");
    assert_eq!(
        err,
        SystemError::IpcQueueFull {
            service: "peer".to_string(),
        }
    );
    let record = rt.last_audit().unwrap();
    assert_eq!(record.action, "ipc.send");
    assert_eq!(record.outcome, AuditOutcome::Denied);
    assert_eq!(record.code, "ipc-queue-full");
    assert_eq!(rt.ipc_pending("peer").unwrap(), MAX_IPC_QUEUE);

    for index in 0..MAX_IPC_QUEUE {
        let message = rt
            .ipc_try_recv(&peer)
            .expect("try recv")
            .expect("queued message");
        assert_eq!(message.payload, vec![index as u8]);
    }
    assert_eq!(rt.ipc_try_recv(&peer).unwrap(), None);
    assert_eq!(rt.ipc_poll_depth(&peer).unwrap(), 0);
}

#[test]
fn ipc_typed_endpoints_require_sender_and_receiver_allowlist() {
    let mut rt = runtime();
    start_pair(&mut rt);
    let worker = IpcEndpoint::new("worker").unwrap();
    let peer = IpcEndpoint::new("peer").unwrap();

    // worker has IpcSend only, peer has IpcReceive only by default.
    let err = rt
        .ipc_try_recv(&worker)
        .expect_err("worker has no receive allowlist");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::IpcReceive,
            ..
        }
    ));
    let err = rt
        .ipc_try_send(&peer, &worker, b"x")
        .expect_err("peer has no send allowlist");
    assert!(matches!(
        err,
        SystemError::PolicyDenied {
            operation: Operation::IpcSend,
            ..
        }
    ));
    assert_eq!(rt.ipc_pending("worker").unwrap(), 0);
    let audit = rt.audit_entries();
    assert!(audit.iter().any(|record| {
        record.action == "ipc.try-recv" && record.outcome == AuditOutcome::Denied
    }));
    assert!(audit.iter().any(|record| {
        record.action == "ipc.send"
            && record.target == "worker"
            && record.outcome == AuditOutcome::Denied
    }));

    // Explicit allowlisting enables the reverse direction.
    rt.allow_operation("peer", Operation::IpcSend);
    rt.allow_operation("worker", Operation::IpcReceive);
    rt.ipc_try_send(&peer, &worker, b"reverse").expect("send");
    let message = rt.ipc_try_recv(&worker).unwrap().unwrap();
    assert_eq!(message.from, "peer");
    assert_eq!(message.payload, b"reverse");
}

#[test]
fn capability_management_authorizes_before_target_lookup() {
    let mut rt = runtime();
    register(&mut rt, "worker").expect("register worker");
    rt.request_capability("worker", Capability::ReadStorage)
        .expect("request");

    // peer has no manage-services action; known and unknown targets must
    // produce identical policy denials with no state change.
    for capability in all_capabilities() {
        let known = rt
            .grant_capability("peer", "worker", capability)
            .expect_err("grant denied");
        let unknown = rt
            .grant_capability("peer", "ghost", capability)
            .expect_err("grant denied");
        assert_eq!(known, unknown);
        assert!(matches!(
            known,
            SystemError::PolicyDenied {
                operation: Operation::CapabilityGrant,
                ..
            }
        ));
        let known = rt
            .revoke_capability("peer", "worker", capability)
            .expect_err("revoke denied");
        let unknown = rt
            .revoke_capability("peer", "ghost", capability)
            .expect_err("revoke denied");
        assert_eq!(known, unknown);
        assert!(matches!(
            known,
            SystemError::PolicyDenied {
                operation: Operation::CapabilityRevoke,
                ..
            }
        ));
    }
    let known = rt
        .query_capabilities("peer", "worker")
        .expect_err("query denied");
    let unknown = rt
        .query_capabilities("peer", "ghost")
        .expect_err("query denied");
    assert_eq!(known, unknown);
    assert!(matches!(
        known,
        SystemError::PolicyDenied {
            operation: Operation::CapabilityQuery,
            ..
        }
    ));
    // Pending request and grant state are untouched by denied operations.
    let summary = rt.query_capabilities("controller", "worker").unwrap();
    assert!(summary.is_pending(Capability::ReadStorage));
    assert!(summary.granted_names().is_empty());
    let actions: Vec<&str> = rt
        .audit_entries()
        .into_iter()
        .map(|record| record.action)
        .collect();
    assert!(actions.contains(&"capability.grant"));
    assert!(actions.contains(&"capability.revoke"));
    assert!(actions.contains(&"capability.query"));
    assert!(rt
        .audit_entries()
        .iter()
        .filter(|record| {
            matches!(
                record.action,
                "capability.grant" | "capability.revoke" | "capability.query"
            ) && record.actor == "peer"
        })
        .all(|record| record.outcome == AuditOutcome::Denied
            && record.code == "policy-denied"));
}

#[test]
fn capability_query_bounds_long_target_labels_in_audit() {
    let mut rt = runtime();
    let long = "a".repeat(300);
    let err = rt
        .query_capabilities("controller", &long)
        .expect_err("unknown service");
    assert_eq!(err, SystemError::UnknownService(long.clone()));
    let record = rt.last_audit().expect("audit");
    assert_eq!(record.action, "capability.query");
    assert_eq!(record.outcome, AuditOutcome::Failed);
    assert_eq!(record.code, "unknown-service");
    assert!(record.target.len() <= MAX_LABEL_BYTES + 3);
    assert!(record.target.ends_with("..."));
}

#[test]
fn ipc_per_recipient_queues_are_independent_and_fifo() {
    let mut rt = runtime();
    rt.allow_operation("peer", Operation::IpcSend);
    rt.allow_operation("worker", Operation::IpcReceive);
    start_pair(&mut rt);
    let worker = IpcEndpoint::new("worker").unwrap();
    let peer = IpcEndpoint::new("peer").unwrap();

    rt.ipc_try_send(&worker, &peer, b"m1").expect("m1");
    rt.ipc_try_send(&worker, &peer, b"m2").expect("m2");
    rt.ipc_try_send(&peer, &worker, b"r1").expect("r1");
    assert_eq!(rt.ipc_poll_depth(&peer).unwrap(), 2);
    assert_eq!(rt.ipc_poll_depth(&worker).unwrap(), 1);

    let first = rt.ipc_try_recv(&peer).unwrap().unwrap();
    let second = rt.ipc_try_recv(&peer).unwrap().unwrap();
    assert_eq!(first.payload, b"m1");
    assert_eq!(second.payload, b"m2");
    assert_eq!(rt.ipc_poll_depth(&peer).unwrap(), 0);
    // Worker's queue is unaffected by peer draining its own queue.
    assert_eq!(rt.ipc_poll_depth(&worker).unwrap(), 1);
    let reply = rt.ipc_try_recv(&worker).unwrap().unwrap();
    assert_eq!(reply.from, "peer");
    assert_eq!(reply.payload, b"r1");
    assert_eq!(rt.ipc_try_recv(&worker).unwrap(), None);
}

#[test]
fn ipc_queue_full_on_one_recipient_does_not_block_other_endpoints() {
    let mut rt = runtime();
    rt.allow_operation("peer", Operation::IpcSend);
    rt.allow_operation("worker", Operation::IpcReceive);
    start_pair(&mut rt);
    let worker = IpcEndpoint::new("worker").unwrap();
    let peer = IpcEndpoint::new("peer").unwrap();

    for index in 0..MAX_IPC_QUEUE {
        rt.ipc_try_send(&worker, &peer, &[index as u8])
            .expect("fill peer");
    }
    assert!(matches!(
        rt.ipc_try_send(&worker, &peer, b"overflow"),
        Err(SystemError::IpcQueueFull { .. })
    ));
    // Reverse direction has its own queue and remains available.
    let receipt = rt
        .ipc_try_send(&peer, &worker, b"still-works")
        .expect("worker queue is independent");
    assert_eq!(receipt.queued, 1);
    assert_eq!(rt.ipc_poll_depth(&worker).unwrap(), 1);
    assert_eq!(rt.ipc_poll_depth(&peer).unwrap(), MAX_IPC_QUEUE);
    assert_eq!(
        rt.ipc_try_recv(&worker).unwrap().unwrap().payload,
        b"still-works"
    );
    // Peer queue was not modified by the failed overflow send.
    assert_eq!(rt.ipc_try_recv(&peer).unwrap().unwrap().payload, vec![0]);
    assert_eq!(rt.ipc_poll_depth(&peer).unwrap(), MAX_IPC_QUEUE - 1);
}
