//! Compare's scope: the two studies the Compare page shows and the assistant
//! is told about. It is one setting, whose key only this module knows.

use anyhow::{Result, bail};
use rbc_wire::CompareScope;
use rusqlite::{Connection, params};

use crate::refusal::not_found;
use crate::settings::read_setting;
use crate::studies::read_study;
use crate::{Db, Refusal};

/// The setting the scope is stored under, as JSON; a cleared scope is "".
const COMPARE_SCOPE: &str = "compare_scope";

impl Db {
    /// The two studies being compared, if any.
    pub fn compare_scope(&self) -> Result<Option<CompareScope>> {
        read_scope(&self.conn())
    }

    /// Compare these two studies from now on. Both are looked up in the
    /// transaction that stores the scope, so it cannot name a study deleted
    /// in between.
    pub fn set_compare_scope(&self, scope: &CompareScope) -> Result<()> {
        if scope.left == scope.right {
            bail!(Refusal::Invalid(
                "a study cannot be compared with itself".into()
            ));
        }
        let stored = serde_json::to_string(scope)?;
        self.write(|tx| {
            for id in [&scope.left, &scope.right] {
                if read_study(tx, id)?.is_none() {
                    bail!(not_found("study", id));
                }
            }
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![COMPARE_SCOPE, stored],
            )?;
            Ok(())
        })
    }

    /// Stop comparing.
    pub fn clear_compare_scope(&self) -> Result<()> {
        self.write(clear_scope)
    }
}

/// A value that does not read as a scope ("" once cleared) is none.
fn read_scope(conn: &Connection) -> Result<Option<CompareScope>> {
    Ok(read_setting(conn, COMPARE_SCOPE)?.and_then(|raw| serde_json::from_str(&raw).ok()))
}

/// End a comparison that names `study_id`: one with a study that is gone
/// compares nothing.
pub(crate) fn end_comparison_with(conn: &Connection, study_id: &str) -> Result<()> {
    if read_scope(conn)?.is_some_and(|scope| scope.left == study_id || scope.right == study_id) {
        clear_scope(conn)?;
    }
    Ok(())
}

fn clear_scope(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE settings SET value = '' WHERE key = ?1",
        params![COMPARE_SCOPE],
    )?;
    Ok(())
}
