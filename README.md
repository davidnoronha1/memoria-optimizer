# memoria-optimizer

An offline Rust tool that compresses the freehand ink strokes stored by
[Memoria](https://github.com/davidnoronha1/memoria), a Flutter
infinite-canvas note app. It simplifies each polyline stroke and refits it
as a chain of cubic Bézier curves. The result is written back into the
same SQLite database, where Memoria renders the curves in place of the
original strokes.

## What it does

Memoria saves each pen stroke as a dense list of sampled points in the
`POLYLINE_STROKES` table. Each stroke's points are stored in one BLOB. The
optimizer runs these steps on that database:

1. **Load** every row of `POLYLINE_STROKES` and decode the `POINTS` blob.
   The blob format is a `u32` little-endian count followed by `(f32 x, f32 y)` pairs.
2. **Simplify** each stroke with Ramer–Douglas–Peucker (epsilon = 0.5
   canvas units), implemented in `src/rdp.rs`. The simplified points are
   **written back** to `POLYLINE_STROKES`.
3. **Fit curves.** For every stroke with at least 3 points, it fits cubic
   Bézier segments with `flo_curves`' `Curve::fit_from_points`, using an
   error tolerance of 1.0.
4. **Store** the curves in `BCURVE_STROKES`. Each row gets a new ULID
   `SID`, a `REPLACES_SID` pointing at the original polyline, and the
   original transform, bounding box, width and colour. The curves go into
   `BEZIER_POINTS` as a `u32` curve count followed by 4 control points per curve.

On the app side, Memoria's viewport query skips any polyline whose SID
appears in `BCURVE_STROKES.REPLACES_SID`. It loads the Bézier version
instead through its `BStroke` class.

## Usage

Requires a Rust toolchain that supports edition 2024 (Rust 1.85 or later).

```bash
cargo run --release -- /path/to/memoria.db
# or
MEMORIA_DB=/path/to/memoria.db cargo run --release
```

Memoria prints its database path at startup
(`Database path: ...`).

> **Back up the database first.** The tool rewrites `POLYLINE_STROKES.POINTS`
> in place and runs `DROP TABLE IF EXISTS BCURVE_STROKES` before
> recreating it. Close Memoria while it runs.

## Known limitations

- The recreated `BCURVE_STROKES` table lacks the foreign key and indexes
  that Memoria's own schema (`lib/db/tbl_create.dart`) defines. New Bézier
  strokes are also not registered in the `STROKES` table. If Memoria
  starts up later, `CREATE ... IF NOT EXISTS` does not restore them.
- The RDP and fit tolerances are hard-coded.
- There are no tests yet.

## Tech stack

Rust (edition 2024), tokio, sqlx (SQLite), flo_curves, ulid.

## Project structure

```
src/main.rs   load → simplify → fit → store pipeline, blob (de)serialisation
src/rdp.rs    Ramer–Douglas–Peucker polyline simplification
```
