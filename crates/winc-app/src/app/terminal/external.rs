//! 外部终端启动请求：在请求方终端所在的终端容器新建标签，或拆分当前活动终端标签。

use super::helper::{Launch, os_bytes};
use super::*;
use crate::app::Focus;
use crate::app::workspace::panes::TabDrop;
use winc_pty::protocol::Size;

impl App {
    /// 处理外部终端启动请求：直接以给定的程序和参数启动，不经过交互式 shell。
    pub(crate) fn open_terminal_request(&mut self, request: crate::cli::TerminalRequest) {
        if !self.terminal_enabled() {
            return;
        }
        if self.terminal.crashed {
            self.restart_terminal_tab();
        }
        let launch = Launch {
            program: Some(os_bytes(request.program.as_os_str())),
            args: (request.args.iter())
                .map(|arg| os_bytes(arg.as_os_str()))
                .collect(),
            login: false,
            cwd: os_bytes(request.cwd.as_os_str()),
            env: (request.set.into_iter())
                .map(|(key, value)| (key.into_bytes(), value.into_bytes()))
                .collect(),
            env_remove: (request.unset.into_iter())
                .map(String::into_bytes)
                .collect(),
            external: true,
        };
        let name = request.name.unwrap_or_default();
        let focus = request.focus;
        let split = match request.mode {
            // 指定了要拆分的窗格就拆它所在的标签；没有指定时拆当前活动的终端标签，没有标签时
            // 退化为新建标签。
            crate::cli::TerminalMode::Split => request
                .origin
                .filter(|id| self.terminal.group_of(*id).is_some())
                .or_else(|| {
                    self.terminal
                        .tab()
                        .filter(|tab| tab.ended.is_none())
                        .map(|tab| tab.id)
                }),
            crate::cli::TerminalMode::Window => None,
        };
        if let Some(into) = split {
            let group = self
                .terminal
                .group_of(into)
                .unwrap_or(self.terminal.group_at);
            self.queue_external_terminal(launch, name, focus, Some(into), None, group);
            if focus {
                self.set_focus(Focus::Terminal);
            }
            return;
        }
        // `window` 放在请求方终端所在的终端容器；找不到请求方（没有窗格编号或已关闭）时，
        // 按当前活动终端所在的容器放置。
        let origin = request.origin.and_then(|id| self.terminal.group_of(id));
        let editor = match origin {
            Some(group) => self.terminal.editor_at(group).is_some(),
            None => self.terminal_in_editor(),
        };
        if editor {
            let drop = TabDrop::Into {
                pane: self.editor.panes.focused,
                at: None,
            };
            let size = self.editor_terminal_size();
            let group = self.ensure_terminal_panel_group();
            self.queue_external_terminal(launch, name, focus, None, Some((drop, size)), group);
            return;
        }
        let group = origin.unwrap_or(self.terminal.group_at);
        let dock = self.terminal.group_dock(group);
        self.reveal_terminal_dock(dock);
        self.set_dock_open(dock, true);
        if self.aux_tab_group(group) {
            self.hide_aux_tab(dock);
        }
        if self.terminal.height <= 0.0 {
            self.terminal.height = DEFAULT_HEIGHT;
        }
        if focus && group != self.terminal.group_at {
            self.focus_terminal_group(group);
        }
        self.queue_external_terminal(launch, name, focus, None, None, group);
        if focus {
            self.set_focus(Focus::Terminal);
        }
    }

    /// 终端请求能否受理：指定了要拆分的窗格时必须仍然存在。
    pub(crate) fn accepts_terminal_request(&self, request: &crate::cli::TerminalRequest) -> bool {
        match request.mode {
            crate::cli::TerminalMode::Split => request
                .origin
                .is_none_or(|id| self.terminal.group_of(id).is_some()),
            crate::cli::TerminalMode::Window => true,
        }
    }

    /// 把一个外部启动的终端排进待建队列。
    fn queue_external_terminal(
        &mut self,
        launch: Launch,
        name: String,
        focus: bool,
        into: Option<u16>,
        editor: Option<(TabDrop, Size)>,
        group: usize,
    ) {
        let cwd = launch.cwd.clone();
        let t = &mut self.terminal;
        t.want_shells.resize(t.want.len(), None);
        t.want_shells.push(None);
        t.want_focus.resize(t.want.len(), true);
        t.want_focus.push(focus);
        t.want_into.resize(t.want.len(), None);
        t.want_into.push(into);
        t.want_editor.resize(t.want.len(), None);
        t.want_editor.push(editor);
        t.want_names.resize(t.want.len(), String::new());
        t.want_names.push(name);
        t.want_launch.resize(t.want.len(), None);
        t.want_launch.push(Some(launch));
        t.want_groups.resize(t.want.len(), t.group_at);
        t.want_groups.push(group);
        t.want.push(cwd);
        t.want_active = None;
        self.start_terminal();
        self.relayout();
        self.request_redraw();
    }
}
