// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts, and work in the background.

use super::{Command, Run, plain, text};

pub(super) fn list() -> Vec<Command> {
    let outside = Run::Outside;
    vec![
        Command {
            keys: &["Ctrl+Return"],
            words: "code",
            inputs: vec![text("code", "Code", "Python; the scene is `app`")],
            ..plain(
                "run_script",
                "Run Script",
                ("Script", 0),
                "Run the Python in the panel",
                outside(|d, _, a| {
                    d.python().run(d, a.text("code"));
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+."],
            words: "cancel kill endless",
            ..plain(
                "stop_script",
                "Stop Script",
                ("Script", 0),
                "Stop the running script, whatever it is doing",
                outside(|d, _, _| {
                    d.python().stop();
                    Ok(())
                }),
            )
        },
        Command {
            words: "cancel",
            ..plain(
                "stop_jobs",
                "Stop Background Work",
                ("Edit", 3),
                "Stop everything that runs in the background",
                outside(|d, _, _| {
                    d.jobs().now().iter().filter(|j| !j.must).for_each(|j| j.stop());
                    Ok(())
                }),
            )
        },
    ]
}
