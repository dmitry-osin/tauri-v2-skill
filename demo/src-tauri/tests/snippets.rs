#![allow(dead_code)]

#[path = "examples/advanced_runtime_reference_0.rs"]
mod advanced_runtime_reference_0;
#[path = "examples/advanced_runtime_reference_1.rs"]
mod advanced_runtime_reference_1;
#[path = "examples/files_and_network_1.rs"]
mod files_and_network_1;
#[path = "examples/ipc_patterns_1.rs"]
mod ipc_patterns_1;
#[path = "examples/ipc_patterns_3.rs"]
mod ipc_patterns_3;
#[path = "examples/ipc_patterns_4.rs"]
mod ipc_patterns_4;
#[path = "examples/updater_distribution_reference_0.rs"]
mod updater_distribution_reference_0;
mod ipc_patterns_0 {
    include!("examples/ipc_patterns_0.rs");

    #[test]
    fn arithmetic_rejects_bad_inputs() {
        let divide = |a, b| {
            calculate(Calculation {
                left_value: a,
                right_value: b,
                operation: Operation::Div,
            })
        };
        assert!(matches!(divide(10, 5), Ok(2)));
        assert!(matches!(divide(1, 0), Err(CalcError::DivisionByZero)));
        assert!(matches!(divide(i32::MIN, -1), Err(CalcError::Overflow)));
    }
}

mod ipc_patterns_2 {
    include!("examples/ipc_patterns_2.rs");

    #[test]
    fn channel_serializes_one_terminal_message() {
        let (tx, rx) = std::sync::mpsc::channel();
        let channel = tauri::ipc::Channel::new(move |message| {
            tx.send(message.deserialize::<serde_json::Value>().unwrap())
                .unwrap();
            Ok(())
        });
        tauri::async_runtime::block_on(demo_progress(channel)).unwrap();
        let actual: Vec<_> = rx.try_iter().collect();
        assert_eq!(
            actual,
            vec![
                serde_json::json!({"event":"advanced","data":{"percent":25}}),
                serde_json::json!({"event":"advanced","data":{"percent":50}}),
                serde_json::json!({"event":"advanced","data":{"percent":75}}),
                serde_json::json!({"event":"complete"}),
            ]
        );
    }

    #[test]
    fn channel_stops_when_receiver_closes() {
        let channel = tauri::ipc::Channel::new(|_| Err(std::io::Error::other("closed").into()));
        assert_eq!(
            tauri::async_runtime::block_on(demo_progress(channel)),
            Err("receiver_closed")
        );
    }
}

#[cfg(desktop)]
mod files_and_network_0 {
    include!("examples/files_and_network_0.rs");

    #[test]
    fn picker_is_reserved_before_dispatch() {
        let gate = ImportGate::default();
        let permit = gate.reserve().unwrap();
        assert!(gate.reserve().is_err());
        drop(permit);
        assert!(gate.reserve().is_ok());
    }

    fn read(bytes: &[u8]) -> Result<String, &'static str> {
        use std::io::{Seek, Write};
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        file.rewind().unwrap();
        read_text(file)
    }

    #[test]
    fn import_checks_real_file_size() {
        const LIMIT: usize = 2 * 1024 * 1024;
        assert_eq!(read(&vec![b'a'; LIMIT]).unwrap().len(), LIMIT);
        assert_eq!(read(&vec![b'a'; LIMIT + 1]), Err("unsupported_file"));
    }

    #[test]
    fn import_requires_utf8() {
        assert_eq!(read("Example café".as_bytes()).unwrap(), "Example café");
        assert_eq!(read(&[0xff]), Err("invalid_utf8"));
    }
}
