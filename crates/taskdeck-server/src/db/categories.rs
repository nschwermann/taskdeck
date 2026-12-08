//! Categories.

use rusqlite::{Connection, Row, params};
use taskdeck_core::api::{Category, CategoryPatch, NewCategory};
use taskdeck_core::{Color, text};

use super::rows::{self, col};
use super::{Writer, new_id};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, slug, name, color, created_at, updated_at, deleted_at, rev";

fn from_row(row: &Row<'_>) -> AppResult<Category> {
    Ok(Category {
        id: col(row, "id")?,
        slug: rows::slug(row, "slug")?,
        name: col(row, "name")?,
        color: rows::color(row, "color")?,
        created_at: rows::timestamp(row, "created_at")?,
        updated_at: rows::timestamp(row, "updated_at")?,
        deleted_at: rows::opt_timestamp(row, "deleted_at")?,
        rev: col(row, "rev")?,
    })
}

fn slug_taken(slug: &str) -> String {
    format!("a category with slug `{slug}` already exists")
}

/// All live categories, by slug.
pub fn all(conn: &Connection) -> AppResult<Vec<Category>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM categories WHERE deleted_at IS NULL ORDER BY slug"
    ))?;
    rows::collect(stmt.query([])?, from_row)
}

/// The live category `id`.
pub fn get(conn: &Connection, id: &str) -> AppResult<Category> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM categories WHERE id = ?1 AND deleted_at IS NULL"
    ))?;
    rows::first(stmt.query([id])?, from_row)?.ok_or(AppError::NotFound("category"))
}

/// Every category written after `rev`, deleted ones included.
pub fn changed_since(conn: &Connection, rev: i64) -> AppResult<Vec<Category>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM categories WHERE rev > ?1 ORDER BY rev"
    ))?;
    rows::collect(stmt.query([rev])?, from_row)
}

/// Creates a category.
pub fn create(w: &mut Writer<'_>, input: NewCategory) -> AppResult<Category> {
    let name = match input.name {
        Some(name) => text::title("name", &name)?,
        None => input.slug.to_string(),
    };
    let color = input.color.unwrap_or(Color::Gray);
    let id = new_id();
    let rev = w.rev()?;
    w.conn()
        .execute(
            "INSERT INTO categories (id, slug, name, color, created_at, updated_at, rev)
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
pub fn update(w: &mut Writer<'_>, id: &str, patch: CategoryPatch) -> AppResult<Category> {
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
    if after == before {
        return Ok(before);
    }
    let rev = w.rev()?;
    w.conn()
        .execute(
            "UPDATE categories SET slug = ?2, name = ?3, color = ?4, updated_at = ?5, rev = ?6
             WHERE id = ?1",
            params![
                id,
                after.slug.as_str(),
                after.name,
                after.color.as_str(),
                w.now().as_str(),
                rev
            ],
        )
        .map_err(|e| AppError::on_unique_violation(e, || slug_taken(after.slug.as_str())))?;
    get(w.conn(), id)
}

/// Deletes a category and takes it off every task that had it.
pub fn delete(w: &mut Writer<'_>, id: &str) -> AppResult<()> {
    get(w.conn(), id)?;
    let rev = w.rev()?;
    let now = w.now().as_str().to_owned();
    w.conn().execute(
        "UPDATE tasks SET category_id = NULL, updated_at = ?2, rev = ?3 WHERE category_id = ?1",
        params![id, now, rev],
    )?;
    w.conn().execute(
        "UPDATE categories SET deleted_at = ?2, updated_at = ?2, rev = ?3 WHERE id = ?1",
        params![id, now, rev],
    )?;
    Ok(())
}
