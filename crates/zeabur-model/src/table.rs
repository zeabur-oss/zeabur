//! kube-apiserver's Table rendering of a list, the columns `kubectl get` prints [k8s-table].
//!
//! A custom resource's columns are its CRD's `additionalPrinterColumns` after `Name`, or `Age`
//! when the CRD declares none; kube-apiserver evaluates each column's JSON path.
//!
//! [k8s-table]: https://kubernetes.io/docs/reference/using-api/api-concepts/#receiving-resources-as-tables

use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// A column of a Table, as `meta.k8s.io/v1` `TableColumnDefinition` names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct TableColumnDefinition {
    /// The heading.
    pub name: String,
    /// The OpenAPI type of its cells: `integer`, `number`, `string`, `boolean` or `date`.
    #[serde(rename = "type")]
    pub type_: String,
    /// The OpenAPI format, such as `name` for the object's name.
    #[serde(default)]
    pub format: String,
    /// What the column holds.
    #[serde(default)]
    pub description: String,
    /// `0` for the columns `kubectl get` prints; higher only with `-o wide`.
    #[serde(default)]
    pub priority: i32,
}

/// The rows of a Table, each with what identifies its object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    /// The columns.
    pub column_definitions: Vec<TableColumnDefinition>,
    /// The rows.
    pub rows: Vec<TableRow>,
}

/// A row of a [`Table`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableRow {
    /// The object's name.
    pub name: String,
    /// The object's namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// The object's uid.
    pub uid: String,
    /// The object that controls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<RowController>,
    /// When the object was last written; never sent.
    #[serde(skip)]
    pub written_at: Option<Timestamp>,
    /// One cell per column, as `kubectl get` prints it; `None` for `<none>`.
    pub cells: Vec<Option<String>>,
}

/// The owner of a [`TableRow`]'s object that has `controller: true`, in the same namespace.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowController {
    /// Its API group; never sent.
    #[serde(skip)]
    pub group: String,
    /// Its kind.
    pub kind: String,
    /// Its name.
    pub name: String,
}

impl Table {
    /// Only the columns `kubectl get` prints, those of priority `0`.
    #[must_use]
    pub fn printed(self) -> Self {
        let keep: Vec<bool> = self
            .column_definitions
            .iter()
            .map(|c| c.priority == 0)
            .collect();
        let pick = |cells: Vec<Option<String>>| {
            cells
                .into_iter()
                .zip(&keep)
                .filter_map(|(cell, keep)| keep.then_some(cell))
                .collect()
        };
        Self {
            column_definitions: self
                .column_definitions
                .into_iter()
                .filter(|c| c.priority == 0)
                .collect(),
            rows: self
                .rows
                .into_iter()
                .map(|row| TableRow {
                    cells: pick(row.cells),
                    ..row
                })
                .collect(),
        }
    }
}
