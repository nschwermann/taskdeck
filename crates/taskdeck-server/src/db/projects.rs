//! Projects.

use rusqlite::{Connection, Row, params};
use taskdeck_core::api::{NewProject, Project, ProjectPatch};
use taskdeck_core::{Color, text};

use super::rows::{self, col};
use super::{Writer, new_id};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, slug, name, color, archived, created_at, updated_at, deleted_at, rev";

fn from_row(row: &Row<'_>) -> AppResult<Project> {
    Ok(Project {
        id: col(row, "id")?,
        slug: rows::slug(row, "slug")?,
        name: col(row, "name")?,
        color: rows::color(row, "color")?,
        archived: col(row, "archived")?,
        created_at: rows::timestamp(row, "created_at")?,
        updated_at: rows::timestamp(row, "updated_at")?,
        deleted_at: rows::opt_timestamp(row, "deleted_at")?,
        rev: col(row, "rev")?,
    })
}

fn slug_taken(slug: &str) -> String {
    format!("a project with slug `{slug}` already exists")
}

/// All live projects, by slug.
pub fn all(conn: &Connection) -> AppResult<Vec<Project>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM projects WHERE deleted_at IS NULL ORDER BY slug"
    ))?;
    rows::collect(stmt.query([])?, from_row)
}

/// The live project `id`.
pub fn get(conn: &Connection, id: &str) -> AppResult<Project> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM projects WHERE id = ?1 AND deleted_at IS NULL"
    ))?;
    rows::first(stmt.query([id])?, from_row)?.ok_or(AppError::NotFound("project"))
}

/// Every project written after `rev`, deleted ones included.
pub fn changed_since(conn: &Connection, rev: i64) -> AppResult<Vec<Project>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM projects WHERE rev > ?1 ORDER BY rev"
    ))?;
    rows::collect(stmt.query([rev])?, from_row)
}

/// Creates a project.
pub fn create(w: &mut Writer<'_>, input: NewProject) -> AppResult<Project> {
    let name = match input.name {
        Some(name) => text::title("name", &name)?,
        None => input.slug.to_string(),
    };
    let color = input.color.unwrap_or(Color::Gray);
    let id = new_id();
    let rev = w.rev()?;
    w.conn()
        .execute(
            "INSERT INTO projects (id, slug, name, color, created_at, updated_at, rev)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
            params![
                id,
                input.slug.as_str(),
                name,
                color.as_str(),
                w.now().as_str(),
                rev
            ],
        )
        .map_err(|e| AppError::on_unique_violation(e, || slug_taken(input.slug.as_str())))?;
    get(w.conn(), &id)
}

/// Applies a partial update.
pub fn update(w: &mut Writer<'_>, id: &str, patch: ProjectPatch) -> AppResult<Project> {
    let before = get(w.conn(), id)?;
    let mut after = before.clone();
    if let Some(slug) = patch.slug {
        after.slug = slug;
    }
    if let Some(name) = patch.name {
        after.name = text::title("name", &name)?;
    }
    if let Some(color) = patch.color {
        after.color = color;
    }
    if let Some(archived) = patch.archived {
        after.archived = archived;
    }
    if after == before {
        return Ok(before);
    }
    let rev = w.rev()?;
    w.conn()
        .execute(
            "UPDATE projects SET slug = ?2, name = ?3, color = ?4, archived = ?5, updated_at = ?6, rev = ?7
             WHERE id = ?1",
            params![
                id,
                after.slug.as_str(),
                after.name,
                after.color.as_str(),
                after.archived,
                w.now().as_str(),
                rev
            ],
        )
        .map_err(|e| AppError::on_unique_violation(e, || slug_taken(after.slug.as_str())))?;
    get(w.conn(), id)
}

/// Deletes a project and takes it off every task that had it.
pub fn delete(w: &mut Writer<'_>, id: &str) -> AppResult<()> {
    get(w.conn(), id)?;
    let rev = w.rev()?;
    let now = w.now().as_str().to_owned();
    w.conn().execute(
        "UPDATE tasks SET project_id = NULL, updated_at = ?2, rev = ?3 WHERE project_id = ?1",
        params![id, now, rev],
    )?;
    w.conn().execute(
        "UPDATE projects SET deleted_at = ?2, updated_at = ?2, rev = ?3 WHERE id = ?1",
        params![id, now, rev],
    )?;
    Ok(())
}
