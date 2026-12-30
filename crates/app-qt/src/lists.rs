// SPDX-License-Identifier: GPL-3.0-or-later
//! The two long lists, as Qt wants them: it asks for a row only when that is in sight, so they cost the same however big the
//! scene is.

use std::cell::RefCell;
use std::collections::HashSet;
use std::pin::Pin;
use std::sync::Arc;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant, QVector};
use orrastra_core::{Reading, RowKind};
use orrastra_scene::Name;

use crate::settings::{Entry, What};

#[cxx_qt::bridge]
pub mod ffi {
    unsafe extern "C++Qt" {
        include!(<QtCore/QAbstractListModel>);
        #[qobject]
        type QAbstractListModel;
    }

    unsafe extern "C++" {
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvector.h");
        type QVector_i32 = cxx_qt_lib::QVector<i32>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        /// The objects of the scene, or the settings of what is picked.
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qproperty(bool, settings)]
        type LongList = super::LongListRust;

        /// Reads the newest. Rows in sight are asked for again; the list stays where it was scrolled to.
        #[qinvokable]
        fn renew(self: Pin<&mut LongList>);

        #[qinvokable]
        #[cxx_override]
        fn data(self: &LongList, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        fn role_names(self: &LongList) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        fn row_count(self: &LongList, parent: &QModelIndex) -> i32;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[inherit]
        fn begin_insert_rows(self: Pin<&mut LongList>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        fn end_insert_rows(self: Pin<&mut LongList>);
        #[inherit]
        fn begin_remove_rows(self: Pin<&mut LongList>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        fn end_remove_rows(self: Pin<&mut LongList>);
        #[inherit]
        fn index(self: &LongList, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
        #[inherit]
        #[qsignal]
        fn data_changed(self: Pin<&mut LongList>, first: &QModelIndex, last: &QModelIndex, roles: &QVector_i32);
    }
}

#[derive(Default)]
pub struct LongListRust {
    settings: bool,
    many: i32,
}

/// What the lists show. Belongs to the window's thread.
#[derive(Default)]
pub struct Seen {
    pub reading: Arc<Reading>,
    pub picked: HashSet<Name>,
    pub last: Option<Name>,
    pub entries: Vec<Entry>,
}

thread_local! {
    pub static SEEN: RefCell<Seen> = RefCell::default();
}

const OBJECTS: [&str; 7] = ["label", "light", "picked", "last", "inView", "inRender", "node"];
const SETTINGS: [&str; 18] = [
    "label", "what", "node", "setting", "part", "value", "number", "fill", "step", "help", "choices", "on", "changed",
    "open", "low", "high", "last", "said",
];
const FIRST: i32 = 0x100; // Qt::UserRole

impl ffi::LongList {
    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let names = if self.settings { &SETTINGS[..] } else { &OBJECTS };
        let mut all = QHash::default();
        for (role, name) in (FIRST..).zip(names) {
            all.insert(role, QByteArray::from(*name));
        }
        all
    }

    fn row_count(&self, _: &QModelIndex) -> i32 {
        self.many
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let (row, role) = (index.row() as usize, (role - FIRST) as usize);
        SEEN.with_borrow(|seen| {
            if self.settings {
                seen.entries.get(row).map(|e| setting(e, role))
            } else {
                object(seen, row, role)
            }
            .unwrap_or_default()
        })
    }

    fn renew(mut self: Pin<&mut Self>) {
        let settings = self.settings;
        let many = SEEN.with_borrow(|s| {
            if settings {
                s.entries.len()
            } else {
                s.reading.rows.len()
            }
        }) as i32;
        let (old, none) = (self.many, QModelIndex::default());
        if many > old {
            self.as_mut().begin_insert_rows(&none, old, many - 1);
            self.as_mut().rust_mut().many = many;
            self.as_mut().end_insert_rows();
        } else if many < old {
            self.as_mut().begin_remove_rows(&none, many, old - 1);
            self.as_mut().rust_mut().many = many;
            self.as_mut().end_remove_rows();
        }
        let stay = many.min(old);
        if stay > 0 {
            let (first, last) = (self.index(0, 0, &none), self.index(stay - 1, 0, &none));
            self.data_changed(&first, &last, &QVector::default());
        }
    }
}

fn text(what: &str) -> QVariant {
    QVariant::from(&QString::from(what))
}

fn object(seen: &Seen, row: usize, role: usize) -> Option<QVariant> {
    let row = seen.reading.rows.get(row)?;
    Some(match *OBJECTS.get(role)? {
        "label" => text(&row.label),
        "light" => QVariant::from(&(row.kind == RowKind::Light)),
        "picked" => QVariant::from(&seen.picked.contains(&row.node)),
        "last" => QVariant::from(&(seen.last.as_ref() == Some(&row.node))),
        "inView" => QVariant::from(&row.view),
        "inRender" => QVariant::from(&row.render),
        _ => text(&row.node),
    })
}

fn setting(entry: &Entry, role: usize) -> QVariant {
    match SETTINGS[role] {
        "label" => text(&entry.label),
        "what" => text(match entry.what {
            What::Title => "title",
            What::Number => "number",
            What::Choice(_) => "choice",
            What::Switch => "switch",
            What::Text => "text",
        }),
        "node" => text(&entry.node),
        "setting" => text(&entry.setting),
        "part" => QVariant::from(&entry.part),
        "value" => text(&entry.value),
        "number" => QVariant::from(&entry.number),
        "fill" => QVariant::from(&entry.fill),
        "step" => QVariant::from(&entry.step),
        "help" => text(&entry.help),
        "choices" => {
            let What::Choice(all) = &entry.what else {
                return QVariant::default();
            };
            let mut list = cxx_qt_lib::QStringList::default();
            all.iter().for_each(|c| list.append(QString::from(&**c)));
            QVariant::from(&list)
        }
        "on" => QVariant::from(&entry.on),
        "changed" => QVariant::from(&entry.changed),
        "open" => QVariant::from(&entry.open),
        "low" => QVariant::from(&entry.low),
        "high" => QVariant::from(&entry.high),
        "last" => QVariant::from(&entry.last),
        _ => text(&entry.said),
    }
}
