use flo_curves::{BezierCurve, BezierCurveFactory, Coord2};
use sqlx::{sqlite::SqlitePool, Row};
use serde::{Serialize, Deserialize};
mod rdp;


#[derive(Debug, Clone, Serialize, Deserialize)]
struct PolylineStroke {
    sid: String,
    transformation_matrix: Vec<u8>,
    bounding_box: Vec<u8>,
    bounding_box_top: f64,
    bounding_box_left: f64,
    bounding_box_width: f64,
    bounding_box_height: f64,
    stroke_width: f64,
    color: i64,
    points: Vec<(f32, f32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BCurveStroke {
    sid: String,
    replaces_sid: String,
    transformation_matrix: Vec<u8>,
    bounding_box: Vec<u8>,
    bounding_box_top: f64,
    bounding_box_left: f64,
    bounding_box_width: f64,
    bounding_box_height: f64,
    stroke_width: f64,
    color: i64,
    bezier_points: Vec<Vec<(f32, f32)>>, // each inner Vec has exactly 4 points: [P0, P1, P2, P3] (cubic Bézier)
}

#[tokio::main]
async fn main() -> Result<(), sqlx::Error> {
    // --- Database Setup ---
    // Path to a Memoria SQLite database: first CLI argument, else $MEMORIA_DB.
    let db_path = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("MEMORIA_DB").ok())
        .unwrap_or_else(|| {
            eprintln!("usage: memoria-optimizer <path/to/memoria.db>  (or set MEMORIA_DB)");
            std::process::exit(2);
        });
    let database_url = format!("sqlite://{}", db_path);
    let pool = SqlitePool::connect(&database_url).await?;
    println!("Successfully connected to the memoria database!");

    // --- Data Loading ---
    let mut polyline_strokes = load_polyline_strokes(&pool).await?;
    println!("Loaded {} polyline strokes from the database.", polyline_strokes.len());

    // --- Simplify and Update Polyline Strokes ---
    for stroke in &mut polyline_strokes {
        stroke.points = rdp::douglas_peucker(&stroke.points, 0.5);
    }
    update_polyline_strokes(&pool, &polyline_strokes).await?;
    println!("Updated {} polyline strokes with simplified points.", polyline_strokes.len());

    // Print points in the first stroke
    if !polyline_strokes.is_empty() {
        println!("Points in first stroke (count={}):", polyline_strokes[0].points.len());
        for (i, point) in polyline_strokes[0].points.iter().enumerate().take(10) {
            println!("  Point {}: x={}, y={}", i, point.0, point.1);
        }
    }

    // --- Conversion and Optimization ---
    let bcurve_strokes = convert_to_bcurve(&polyline_strokes);
    println!("Converted {} polyline strokes to B-Curve strokes.", bcurve_strokes.len());

    // --- Database Storage ---
    create_bcurve_table(&pool).await?;
    store_bcurve_strokes(&pool, &bcurve_strokes).await?;
    println!("Successfully stored B-Curve strokes in the database.");

    pool.close().await;
    Ok(())
}

async fn load_polyline_strokes(pool: &SqlitePool) -> Result<Vec<PolylineStroke>, sqlx::Error> {
    let rows = sqlx::query("SELECT * FROM POLYLINE_STROKES").fetch_all(pool).await?;
    let mut strokes = Vec::new();

    for row in rows {
        let points_blob: Vec<u8> = row.get("POINTS");
        let points = deserialize_points_from_blob(&points_blob);

        strokes.push(PolylineStroke {
            sid: row.get("SID"),
            transformation_matrix: row.get("TRANSFORMATION_MATRIX"),
            bounding_box: row.get("BOUNDING_BOX"),
            bounding_box_top: row.get("BOUNDING_BOX_TOP"),
            bounding_box_left: row.get("BOUNDING_BOX_LEFT"),
            bounding_box_width: row.get("BOUNDING_BOX_WIDTH"),
            bounding_box_height: row.get("BOUNDING_BOX_HEIGHT"),
            stroke_width: row.get("STROKE_WIDTH"),
            color: row.get("COLOR"),
            points,
        });
    }

    Ok(strokes)
}



fn convert_to_bcurve(polyline_strokes: &[PolylineStroke]) -> Vec<BCurveStroke> {
    polyline_strokes.iter().filter(|polyline| {
        // Filter out any polylines that don't have enough points
        polyline.points.len() >= 3
    }).map(|polyline| {
        // 1. Points were already simplified with Ramer-Douglas-Peucker in main()
        let simplified_points = polyline.points.iter().map(|pt| Coord2(pt.0.into(), pt.1.into())).collect::<Vec<_>>();


        // 2. Fit cubic Bézier curves (adaptive segmentation)
        // epsilon controls geometric error tolerance in units of coordinates
        let bezier_points = flo_curves::bezier::Curve::fit_from_points(&simplified_points, 1.0).unwrap().iter().map(|curve| {
            let x = curve.all_points();
            vec![(x.0.0 as f32, x.0.1 as f32), (x.1.0.0 as f32, x.1.0.1 as f32), (x.1.1.0 as f32, x.1.1.1 as f32), (x.2.0 as f32, x.2.1 as f32)]
        }).collect::<Vec<_>>();

        BCurveStroke {
            sid: ulid::Ulid::new().to_string(),
            replaces_sid: polyline.sid.clone(),
            transformation_matrix: polyline.transformation_matrix.clone(),
            bounding_box: polyline.bounding_box.clone(),
            bounding_box_top: polyline.bounding_box_top,
            bounding_box_left: polyline.bounding_box_left,
            bounding_box_width: polyline.bounding_box_width,
            bounding_box_height: polyline.bounding_box_height,
            stroke_width: polyline.stroke_width,
            color: polyline.color,
            bezier_points,
        }
    }).collect()
}


/// --- Serialization formats requested ---
/// Points blob: LENGTH(u32 LE) followed by POINT(f32 x2) repeated


/// Deserialize points from blob with format LENGTH(u32 LE) POINT(f32 x2) x N
fn deserialize_points_from_blob(blob: &[u8]) -> Vec<(f32, f32)> {
    if blob.len() < 4 {
        eprintln!("Warning: Blob too small to contain length header");
        return Vec::new();
    }
    let len_bytes = [blob[0], blob[1], blob[2], blob[3]];
    let num_points = u32::from_le_bytes(len_bytes) as usize;
    let expected_size = 4 + num_points * 8;
    if blob.len() != expected_size {
        eprintln!(
            "Warning: Blob size {} does not match expected size {} for {} points",
            blob.len(),
            expected_size,
            num_points
        );
        return Vec::new();
    }
    let mut points = Vec::with_capacity(num_points);
    for i in 0..num_points {
        let offset = 4 + i * 8;
        let x = f32::from_le_bytes([
            blob[offset],
            blob[offset + 1],
            blob[offset + 2],
            blob[offset + 3],
        ]);
        let y = f32::from_le_bytes([
            blob[offset + 4],
            blob[offset + 5],
            blob[offset + 6],
            blob[offset + 7],
        ]);
        points.push((x, y));
    }
    points
}

/// Serialize points to blob with format LENGTH(u32 LE) POINT(f32 x2) x N
fn serialize_points_to_blob(points: &[(f32, f32)]) -> Vec<u8> {
    let mut blob = Vec::new();
    let len = points.len() as u32;
    blob.extend_from_slice(&len.to_le_bytes());
    for point in points {
        blob.extend_from_slice(&point.0.to_le_bytes());
        blob.extend_from_slice(&point.1.to_le_bytes());
    }
    blob
}

/// Bezier blob: LENGTH(u32 LE) then for each curve POINT x 4 (P0, P1, P2, P3)
fn serialize_bezier_curves_to_blob(bezier_curves: &[Vec<(f32, f32)>]) -> Vec<u8> {
    let mut blob = Vec::new();
    let len = bezier_curves.len() as u32;
    blob.extend_from_slice(&len.to_le_bytes());
    for curve in bezier_curves {
        for point in curve {
            blob.extend_from_slice(&point.0.to_le_bytes());
            blob.extend_from_slice(&point.1.to_le_bytes());
        }
    }
    blob
}

async fn create_bcurve_table(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DROP TABLE IF EXISTS BCURVE_STROKES").execute(pool).await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS BCURVE_STROKES (
            SID TEXT PRIMARY KEY NOT NULL,
            REPLACES_SID TEXT NOT NULL,
            TRANSFORMATION_MATRIX BLOB NOT NULL,
            BOUNDING_BOX BLOB NOT NULL,
            BOUNDING_BOX_TOP REAL NOT NULL,
            BOUNDING_BOX_LEFT REAL NOT NULL,
            BOUNDING_BOX_WIDTH REAL NOT NULL,
            BOUNDING_BOX_HEIGHT REAL NOT NULL,
            STROKE_WIDTH REAL NOT NULL,
            COLOR INTEGER NOT NULL,
            BEZIER_POINTS BLOB NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn store_bcurve_strokes(pool: &SqlitePool, strokes: &[BCurveStroke]) -> Result<(), sqlx::Error> {
    for stroke in strokes {
        let blob = serialize_bezier_curves_to_blob(&stroke.bezier_points);

        sqlx::query(
            "INSERT OR REPLACE INTO BCURVE_STROKES (SID, REPLACES_SID, TRANSFORMATION_MATRIX, BOUNDING_BOX, BOUNDING_BOX_TOP, BOUNDING_BOX_LEFT, BOUNDING_BOX_WIDTH, BOUNDING_BOX_HEIGHT, STROKE_WIDTH, COLOR, BEZIER_POINTS) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&stroke.sid)
        .bind(&stroke.replaces_sid)
        .bind(&stroke.transformation_matrix)
        .bind(&stroke.bounding_box)
        .bind(stroke.bounding_box_top)
        .bind(stroke.bounding_box_left)
        .bind(stroke.bounding_box_width)
        .bind(stroke.bounding_box_height)
        .bind(stroke.stroke_width)
        .bind(stroke.color)
        .bind(&blob)
        .execute(pool)
        .await?;
    }
    Ok(())
}

async fn update_polyline_strokes(pool: &SqlitePool, strokes: &[PolylineStroke]) -> Result<(), sqlx::Error> {
    for stroke in strokes {
        let blob = serialize_points_to_blob(&stroke.points);
        sqlx::query("UPDATE POLYLINE_STROKES SET POINTS = ? WHERE SID = ?")
            .bind(blob)
            .bind(&stroke.sid)
            .execute(pool)
            .await?;
    }
    Ok(())
}
