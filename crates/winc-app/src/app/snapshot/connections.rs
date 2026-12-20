//! 连接地址簿打开终端的询问对话框测试。

use std::sync::mpsc::{TryRecvError, channel};

use winit::keyboard::{Key, NamedKey};

use crate::app::UserEvent;
use crate::app::connections::TerminalQuestion;
use crate::askpass::{Prompt, Question};

use super::*;

#[test]
fn cancelling_a_connection_terminal_password_stops_only_its_retries() {
    let mut app = app_with(
        &sample_folder("question-terminal-cancel").join("short.rs"),
        false,
    );
    let ask = |app: &mut App, asker: u64| {
        let (reply, answers) = channel();
        app.terminal_questions
            .0
            .send(TerminalQuestion {
                asker,
                question: Question {
                    prompt: Prompt::SshPassword {
                        account: "me".into(),
                        host: "devbox".into(),
                    },
                    reply,
                    remember: None,
                },
            })
            .unwrap();
        app.handle_event(UserEvent::TerminalQuestion);
        answers
    };

    let _first = ask(&mut app, 7);
    assert!(app.overlays.form_dialog.is_some());
    assert!(app.dialog_key(&Key::Named(NamedKey::Escape), "", false));

    let retry = ask(&mut app, 7);
    assert!(app.overlays.form_dialog.is_none());
    assert!(matches!(retry.try_recv(), Err(TryRecvError::Disconnected)));

    let other = ask(&mut app, 8);
    assert!(app.overlays.form_dialog.is_some());
    assert!(matches!(other.try_recv(), Err(TryRecvError::Empty)));
}
