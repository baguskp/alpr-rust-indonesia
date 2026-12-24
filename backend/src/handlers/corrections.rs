use axum::{
    extract::{Path, State},
    Extension, Json,
};
use serde::Serialize;
use sqlx::{Pool, Sqlite};

use crate::{
    error::{AppError, AppErrorResponse},
    models::User,
    state::AppState,
};

#[derive(Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct CorrectionRow {
    /// Bacaan OCR yang salah (plat hasil normalisasi).
    pub raw: String,
    /// Plat benar hasil koreksi manusia.
    pub corrected: String,
    /// Berapa kali koreksi ini sudah dipakai membetulkan bacaan berikutnya.
    pub hits: i64,
    /// Jumlah passage berbeda yang mengonfirmasi pasangan raw -> corrected.
    pub confirmations: i64,
    /// True bila memenuhi ambang runtime (>=3 passage dan >=90% dominan).
    pub qualifying: bool,
    pub updated_at: String,
}

async fn list_correction_rows(db: &Pool<Sqlite>) -> Result<Vec<CorrectionRow>, sqlx::Error> {
    sqlx::query_as::<_, (String, String, i64, i64, i64, String)>(
        r#"
        WITH counts AS (
            SELECT raw, corrected,
                   COUNT(DISTINCT passage_id) AS confirmations,
                   MAX(verified_at) AS updated_at
            FROM plate_correction_evidence
            WHERE raw NOT LIKE '%?%' AND corrected NOT LIKE '%?%'
            GROUP BY raw, corrected
        ),
        totals AS (
            SELECT raw, SUM(confirmations) AS total FROM counts GROUP BY raw
        )
        SELECT c.raw, c.corrected,
               COALESCE((SELECT p.hits FROM plate_corrections p WHERE p.raw = c.raw), 0),
               c.confirmations,
               CASE WHEN c.confirmations >= 3
                          AND c.confirmations * 100 >= t.total * 90
                    THEN 1 ELSE 0 END,
               c.updated_at
        FROM counts c
        JOIN totals t ON t.raw = c.raw
        ORDER BY 5 DESC, c.confirmations DESC, c.raw
        "#,
    )
    .fetch_all(db)
    .await
    .map(|rows| {
        rows.into_iter()
            .map(
                |(raw, corrected, hits, confirmations, qualifying, updated_at)| CorrectionRow {
                    raw,
                    corrected,
                    hits,
                    confirmations,
                    qualifying: qualifying != 0,
                    updated_at,
                },
            )
            .collect()
    })
}

async fn delete_correction_rows(db: &Pool<Sqlite>, raw: &str) -> Result<u64, sqlx::Error> {
    let mut tx = db.begin().await?;
    let evidence = sqlx::query("DELETE FROM plate_correction_evidence WHERE raw = ?")
        .bind(raw)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    let legacy = sqlx::query("DELETE FROM plate_corrections WHERE raw = ?")
        .bind(raw)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    Ok(evidence.max(legacy))
}

async fn clear_correction_rows(db: &Pool<Sqlite>) -> Result<u64, sqlx::Error> {
    let mut tx = db.begin().await?;
    let evidence = sqlx::query("DELETE FROM plate_correction_evidence")
        .execute(&mut *tx)
        .await?
        .rows_affected();
    sqlx::query("DELETE FROM plate_corrections")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(evidence)
}

#[utoipa::path(
    get,
    path = "/api/corrections",
    responses(
        (status = 200, description = "Daftar kamus koreksi", body = [CorrectionRow]),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Corrections"
)]
pub async fn list_corrections(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Vec<CorrectionRow>>, AppError> {
    let rows = list_correction_rows(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(Json(rows))
}

#[utoipa::path(
    delete,
    path = "/api/corrections/{raw}",
    params(("raw" = String, Path, description = "Bacaan OCR salah (kunci kamus)")),
    responses(
        (status = 200, description = "Entri kamus dihapus"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 404, description = "Entri tidak ditemukan", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Corrections"
)]
pub async fn delete_correction(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(raw): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let deleted = delete_correction_rows(&state.db, &raw)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    if deleted == 0 {
        return Err(AppError::not_found(format!(
            "Koreksi {} tidak ditemukan",
            raw
        )));
    }
    Ok(Json(serde_json::json!({ "success": true })))
}

#[utoipa::path(
    post,
    path = "/api/corrections/clear",
    responses(
        (status = 200, description = "Semua entri kamus dihapus"),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "Corrections"
)]
pub async fn clear_corrections(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<serde_json::Value>, AppError> {
    let deleted = clear_correction_rows(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(Json(
        serde_json::json!({ "success": true, "deleted": deleted }),
    ))
}

#[cfg(test)]
mod tests {
    use super::{clear_correction_rows, delete_correction_rows, list_correction_rows};
    use sqlx::sqlite::SqlitePoolOptions;

    async fn pool() -> sqlx::SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!().run(&pool).await.unwrap();
        pool
    }

    async fn insert_evidence(
        pool: &sqlx::SqlitePool,
        read_id: i64,
        passage: &str,
        raw: &str,
        corrected: &str,
    ) {
        sqlx::query(
            "INSERT INTO plate_reads (id, plate, passage_id, confidence, was_allowed) VALUES (?, ?, ?, 0.9, 0)",
        )
        .bind(read_id)
        .bind(raw)
        .bind(passage)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO plate_correction_evidence (plate_read_id, passage_id, raw, corrected)
             VALUES (?, ?, ?, ?)",
        )
        .bind(read_id)
        .bind(passage)
        .bind(raw)
        .bind(corrected)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn lists_evidence_counts_and_threshold_status() {
        let pool = pool().await;
        for id in 1..=3 {
            insert_evidence(&pool, id, &format!("p{id}"), "B123UK", "B1234UK").await;
        }
        insert_evidence(&pool, 10, "p10", "D999UK", "D9999UK").await;
        sqlx::query("INSERT INTO plate_corrections (raw, corrected, hits, confirmations) VALUES ('B123UK', 'B1234UK', 7, 3)")
            .execute(&pool)
            .await
            .unwrap();

        let rows = list_correction_rows(&pool).await.unwrap();
        let active = rows.iter().find(|row| row.raw == "B123UK").unwrap();
        assert_eq!(active.confirmations, 3);
        assert!(active.qualifying);
        assert_eq!(active.hits, 7);
        let pending = rows.iter().find(|row| row.raw == "D999UK").unwrap();
        assert_eq!(pending.confirmations, 1);
        assert!(!pending.qualifying);
    }

    #[tokio::test]
    async fn deleting_a_correction_removes_runtime_evidence() {
        let pool = pool().await;
        for id in 1..=3 {
            insert_evidence(&pool, id, &format!("p{id}"), "B123UK", "B1234UK").await;
        }
        sqlx::query("INSERT INTO plate_corrections (raw, corrected, hits, confirmations) VALUES ('B123UK', 'B1234UK', 7, 3)")
            .execute(&pool)
            .await
            .unwrap();

        assert!(delete_correction_rows(&pool, "B123UK").await.unwrap() > 0);
        let evidence: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM plate_correction_evidence WHERE raw = 'B123UK'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(evidence, 0);
        let legacy: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM plate_corrections WHERE raw = 'B123UK'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(legacy, 0);
    }

    #[tokio::test]
    async fn clearing_removes_evidence_and_legacy_rows() {
        let pool = pool().await;
        insert_evidence(&pool, 1, "p1", "B123UK", "B1234UK").await;
        sqlx::query("INSERT INTO plate_corrections (raw, corrected, hits, confirmations) VALUES ('B123UK', 'B1234UK', 7, 1)")
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(clear_correction_rows(&pool).await.unwrap(), 1);
        let evidence: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plate_correction_evidence")
            .fetch_one(&pool)
            .await
            .unwrap();
        let legacy: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM plate_corrections")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((evidence, legacy), (0, 0));
    }
}
