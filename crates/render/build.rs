// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    orrastra_slang::compile(
        &["queues", "by_rays", "by_own", "slow", "surfaces"]
            .map(|name| format!("shaders/{name}.slang"))
            .each_ref()
            .map(String::as_str),
        &["shaders", "../field/shaders", "../gpu/shaders"],
    );
}
