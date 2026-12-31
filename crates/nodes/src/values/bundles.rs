// SPDX-License-Identifier: GPL-3.0-or-later
//! Bundles: several things of any kind under names in one wire. A name like car/wheel is the wheel in the bundle car.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_geometry::Formula;

use super::lists::listed;
use super::quick;
use crate::points::fits;
use crate::{Bundle, Call, Data, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("bundle_join", |call| {
        let mut all = Bundle::new();
        for (name, data) in bundles(call, "bundles").flatten() {
            if place(&all, name).is_none() {
                all.push((name.clone(), data.clone()));
            }
        }
        Ok(vec![Data::Bundle(all.into())])
    }),
    quick("bundle_names", |call| {
        let mut names = vec![];
        if let Some(bundle) = bundles(call, "bundle").next() {
            all_names(bundle, call.on("deep"), "", &mut names);
        }
        let (kind, like) = (call.word("kind"), call.word("like").trim());
        names.retain(|(name, of)| {
            (kind == "anything" || kind == *of) && (like.is_empty() || fits(name.as_bytes(), like.as_bytes()))
        });
        let names = names.into_iter().map(|(name, _)| name.into()).collect();
        Ok(vec![listed(call.bench, names, "name")?.into()])
    }),
    quick("bundle_put", |call| {
        let path = steps(call.word("name"))?;
        let mut bundle = bundles(call, "bundle").next().cloned().unwrap_or_default();
        let things = HOLDS
            .iter()
            .filter_map(|(input, _)| Some((*input, call.all(input).next()?)));
        let things: Vec<_> = things.collect();
        for (input, thing) in &things {
            let mut path = path.clone();
            if things.len() > 1 {
                path.push(if *input == "inner" { "bundle" } else { input });
            }
            put(&mut bundle, &path, thing);
        }
        Ok(vec![Data::Bundle(bundle.into())])
    }),
    quick("bundle_take", |call| {
        let path = steps(call.word("name"))?;
        let bundle = bundles(call, "bundle").next();
        let found = bundle.and_then(|bundle| look(bundle, &path));
        let mut all = vec![Data::Nothing; HOLDS.len()];
        if let Some(found) = found {
            let kind = said(found);
            let i = HOLDS.iter().position(|(_, said)| *said == kind);
            all[i.expect("a bundle holds these")] = found.clone();
        }
        all.push(Data::Value(Formula::yes(found.is_some())));
        all.push(match bundle {
            Some(bundle) if call.on("remove") => {
                let mut bundle = bundle.clone();
                remove(&mut bundle, &path);
                Data::Bundle(bundle.into())
            }
            Some(bundle) => Data::Bundle(bundle.clone().into()),
            None => Data::Nothing,
        });
        Ok(all)
    }),
];

/// The inputs for what a bundle holds, and how a person calls each.
const HOLDS: [(&str, &str); 6] = [
    ("value", "values"),
    ("geometry", "geometry"),
    ("text", "text"),
    ("field", "field"),
    ("shader", "look"),
    ("inner", "bundle"),
];

fn said(data: &Data) -> &'static str {
    match data {
        Data::Geometry(_) => "geometry",
        Data::Text(_) => "text",
        Data::Field(_) => "field",
        Data::Bundle(_) => "bundle",
        Data::Shader(_) => "look",
        _ => "values",
    }
}

fn bundles<'a>(call: &'a Call, input: &str) -> impl Iterator<Item = &'a Bundle> {
    call.all(input).filter_map(|data| match data {
        Data::Bundle(bundle) => Some(&**bundle),
        _ => None,
    })
}

fn steps(path: &str) -> Result<Vec<&str>> {
    let steps: Vec<&str> = path.trim().trim_matches('/').split('/').map(str::trim).collect();
    ensure!(
        steps.iter().all(|step| !step.is_empty()),
        "Name the thing in the bundle, like shape or car/wheel"
    );
    ensure!(steps.len() <= 32, "Bundles go 32 deep at the most");
    Ok(steps)
}

fn place(bundle: &Bundle, name: &str) -> Option<usize> {
    bundle.iter().position(|(n, _)| **n == *name)
}

fn put(bundle: &mut Bundle, path: &[&str], thing: &Data) {
    let [name, rest @ ..] = path else { return };
    let at = place(bundle, name).unwrap_or_else(|| {
        bundle.push(((*name).into(), Data::Nothing));
        bundle.len() - 1
    });
    let here = &mut bundle[at].1;
    if rest.is_empty() {
        *here = thing.clone();
        return;
    }
    if !matches!(here, Data::Bundle(_)) {
        *here = Data::Bundle(Arc::default());
    }
    if let Data::Bundle(inner) = here {
        put(Arc::make_mut(inner), rest, thing);
    }
}

fn remove(bundle: &mut Bundle, path: &[&str]) {
    let [name, rest @ ..] = path else { return };
    let Some(at) = place(bundle, name) else { return };
    if rest.is_empty() {
        bundle.remove(at);
    } else if let Data::Bundle(inner) = &mut bundle[at].1 {
        remove(Arc::make_mut(inner), rest);
    }
}

fn look<'a>(bundle: &'a Bundle, path: &[&str]) -> Option<&'a Data> {
    let (name, rest) = path.split_first()?;
    let found = &bundle[place(bundle, name)?].1;
    match (rest, found) {
        ([], found) => Some(found),
        (rest, Data::Bundle(inner)) => look(inner, rest),
        _ => None,
    }
}

fn all_names(bundle: &Bundle, deep: bool, before: &str, names: &mut Vec<(String, &'static str)>) {
    for (name, data) in bundle {
        let name = format!("{before}{name}");
        names.push((name.clone(), said(data)));
        if let (true, Data::Bundle(inner)) = (deep, data) {
            all_names(inner, deep, &(name + "/"), names);
        }
    }
}
