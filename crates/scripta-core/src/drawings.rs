//! massCode-compatible `.excalidraw` file storage plus a compact stroke representation.
//!
//! massCode owns Excalidraw JSON files directly in `drawings/`. Scripta preserves that format
//! and currently edits the freedraw subset locally instead of inventing a parallel file format.

use std::fs;
use std::path::PathBuf;

use crate::error::{CoreError, Result};

const EXTENSION: &str = ".excalidraw";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawingRecord {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawingElementKind {
    #[default]
    Freedraw,
    Rectangle,
    Diamond,
    Ellipse,
    Line,
    Arrow,
    Text,
}

impl DrawingElementKind {
    fn from_excalidraw(value: &str) -> Option<Self> {
        match value {
            "freedraw" => Some(Self::Freedraw),
            "rectangle" => Some(Self::Rectangle),
            "diamond" => Some(Self::Diamond),
            "ellipse" => Some(Self::Ellipse),
            "line" => Some(Self::Line),
            "arrow" => Some(Self::Arrow),
            "text" => Some(Self::Text),
            _ => None,
        }
    }

    fn excalidraw_type(self) -> &'static str {
        match self {
            Self::Freedraw => "freedraw",
            Self::Rectangle => "rectangle",
            Self::Diamond => "diamond",
            Self::Ellipse => "ellipse",
            Self::Line => "line",
            Self::Arrow => "arrow",
            Self::Text => "text",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawingStroke {
    pub kind: DrawingElementKind,
    pub points: Vec<[f32; 2]>,
    pub color: String,
    pub text: String,
    /// Excalidraw `backgroundColor`: `"transparent"` (the default) or a fill color for closed
    /// shapes.
    pub fill: String,
    /// Excalidraw `angle`: clockwise rotation in radians about the element's center. The
    /// points stay in the element's unrotated frame exactly like Excalidraw's own model.
    pub angle: f32,
}

/// An embedded raster image element, serialized Excalidraw-style: the element carries the
/// placement rectangle and `fileId`, while the payload lives in the document's `files` map as a
/// data URL.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingImage {
    pub file_id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub mime: String,
    pub data_url: String,
    /// Excalidraw `angle`: clockwise rotation in radians about the image's center.
    pub angle: f32,
}

/// Build the absolute point outline for a draggable Excalidraw shape.
#[must_use]
pub fn drawing_shape_points(
    kind: DrawingElementKind,
    start: [f32; 2],
    end: [f32; 2],
) -> Vec<[f32; 2]> {
    let min_x = start[0].min(end[0]);
    let max_x = start[0].max(end[0]);
    let min_y = start[1].min(end[1]);
    let max_y = start[1].max(end[1]);
    match kind {
        DrawingElementKind::Rectangle => {
            // excalidraw rounds rectangle corners by default: replace each corner with a
            // quarter-circle arc at a proportional radius so the roughening pass picks it up
            let width = max_x - min_x;
            let height = max_y - min_y;
            let radius = (width.min(height) * 0.15).min(32.0);
            if radius < 1.0 {
                return vec![
                    [min_x, min_y],
                    [max_x, min_y],
                    [max_x, max_y],
                    [min_x, max_y],
                    [min_x, min_y],
                ];
            }
            let mut points = Vec::new();
            // screen y grows downward, so the quarter arcs run: top-right 270°→360°,
            // bottom-right 0°→90°, bottom-left 90°→180°, top-left 180°→270°
            let corners = [
                (max_x - radius, min_y + radius, 270.0_f32), // top-right
                (max_x - radius, max_y - radius, 0.0),       // bottom-right
                (min_x + radius, max_y - radius, 90.0),      // bottom-left
                (min_x + radius, min_y + radius, 180.0),     // top-left
            ];
            // start on the top edge after the top-left arc so the path runs clockwise
            points.push([min_x + radius, min_y]);
            points.push([max_x - radius, min_y]);
            for (corner_index, (cx, cy, base_deg)) in corners.iter().enumerate() {
                for step in 0..=3 {
                    let angle = (*base_deg + step as f32 * 30.0).to_radians();
                    points.push([cx + radius * angle.cos(), cy + radius * angle.sin()]);
                }
                match corner_index {
                    0 => points.push([max_x, max_y - radius]),
                    1 => points.push([min_x + radius, max_y]),
                    2 => points.push([min_x, min_y + radius]),
                    _ => {}
                }
            }
            points.push([min_x + radius, min_y]);
            points
        }
        DrawingElementKind::Diamond => {
            let cx = (min_x + max_x) / 2.0;
            let cy = (min_y + max_y) / 2.0;
            vec![
                [cx, min_y],
                [max_x, cy],
                [cx, max_y],
                [min_x, cy],
                [cx, min_y],
            ]
        }
        DrawingElementKind::Ellipse => {
            let cx = (min_x + max_x) / 2.0;
            let cy = (min_y + max_y) / 2.0;
            let rx = (max_x - min_x) / 2.0;
            let ry = (max_y - min_y) / 2.0;
            (0..=32)
                .map(|step| {
                    let angle = step as f32 / 32.0 * std::f32::consts::TAU;
                    [cx + rx * angle.cos(), cy + ry * angle.sin()]
                })
                .collect()
        }
        DrawingElementKind::Line | DrawingElementKind::Arrow | DrawingElementKind::Text => {
            vec![start, end]
        }
        DrawingElementKind::Freedraw => vec![start, end],
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawingsVault {
    root: PathBuf,
}

impl DrawingsVault {
    /// Open/create the `drawings` space directory.
    ///
    /// # Errors
    /// Returns filesystem errors.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into().join("drawings");
        fs::create_dir_all(&root).map_err(|error| CoreError::io(&root, error))?;
        Ok(Self { root })
    }

    /// List drawings sorted by display name.
    ///
    /// # Errors
    /// Returns filesystem errors.
    pub fn list(&self) -> Result<Vec<DrawingRecord>> {
        let mut records = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(|error| CoreError::io(&self.root, error))? {
            let entry = entry.map_err(|error| CoreError::io(&self.root, error))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type().is_ok_and(|kind| kind.is_file())
                || name.starts_with('.')
                || !name.ends_with(EXTENSION)
            {
                continue;
            }
            let id = name.trim_end_matches(EXTENSION).to_string();
            let metadata = entry
                .metadata()
                .map_err(|error| CoreError::io(entry.path(), error))?;
            let created = metadata
                .created()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |duration| duration.as_millis() as u64);
            let updated = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |duration| duration.as_millis() as u64);
            records.push(DrawingRecord {
                name: id.clone(),
                id,
                created_at: created,
                updated_at: updated,
            });
        }
        records.sort_by_key(|record| record.name.to_lowercase());
        Ok(records)
    }

    /// Create an empty drawing and return its record.
    ///
    /// # Errors
    /// Returns invalid-name or filesystem errors.
    pub fn create(&self, name: Option<&str>) -> Result<DrawingRecord> {
        let name = self.unique_name(&sanitize_drawing_name(name.unwrap_or("Untitled")), None);
        let path = self.path(&name)?;
        fs::write(&path, empty_drawing_content()).map_err(|error| CoreError::io(&path, error))?;
        self.record(&name)
    }

    /// Read one drawing's raw Excalidraw JSON.
    ///
    /// # Errors
    /// Returns missing-file or filesystem errors.
    pub fn read(&self, id: &str) -> Result<String> {
        let path = self.path(id)?;
        fs::read_to_string(&path).map_err(|error| CoreError::io(&path, error))
    }

    /// Replace one drawing's raw Excalidraw JSON.
    ///
    /// # Errors
    /// Returns invalid-name or filesystem errors.
    pub fn write(&self, id: &str, content: &str) -> Result<()> {
        let path = self.path(id)?;
        if !path.exists() {
            return Err(CoreError::InvalidInput("drawing not found"));
        }
        fs::write(&path, content).map_err(|error| CoreError::io(&path, error))
    }

    /// Rename a drawing file, preserving a unique massCode-style display name.
    ///
    /// # Errors
    /// Returns invalid-name or filesystem errors.
    pub fn rename(&self, id: &str, name: &str) -> Result<DrawingRecord> {
        let source = self.path(id)?;
        if !source.exists() {
            return Err(CoreError::InvalidInput("drawing not found"));
        }
        let target_name = self.unique_name(&sanitize_drawing_name(name), Some(id));
        let target = self.path(&target_name)?;
        if source != target {
            fs::rename(&source, &target).map_err(|error| CoreError::io(&source, error))?;
        }
        self.record(&target_name)
    }

    /// Duplicate a drawing file.
    ///
    /// # Errors
    /// Returns missing-file or filesystem errors.
    pub fn duplicate(&self, id: &str) -> Result<DrawingRecord> {
        let source = self.path(id)?;
        if !source.exists() {
            return Err(CoreError::InvalidInput("drawing not found"));
        }
        let target_name = self.unique_name(id, None);
        let target = self.path(&target_name)?;
        fs::copy(&source, &target).map_err(|error| CoreError::io(&source, error))?;
        self.record(&target_name)
    }

    /// Delete a drawing file.
    ///
    /// # Errors
    /// Returns filesystem errors.
    pub fn delete(&self, id: &str) -> Result<()> {
        let path = self.path(id)?;
        if path.exists() {
            crate::writetrack::record_delete(&path);
            fs::remove_file(&path).map_err(|error| CoreError::io(&path, error))?;
        }
        Ok(())
    }

    /// Return the validated filesystem path for a drawing id without requiring it to exist.
    ///
    /// # Errors
    /// Returns invalid-name errors.
    pub fn drawing_path(&self, id: &str) -> Result<PathBuf> {
        self.path(id)
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        if id.trim().is_empty()
            || id.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            || id.starts_with('.')
        {
            return Err(CoreError::InvalidInput("invalid drawing id"));
        }
        Ok(self.root.join(format!("{id}{EXTENSION}")))
    }

    fn record(&self, id: &str) -> Result<DrawingRecord> {
        self.list()?
            .into_iter()
            .find(|record| record.id == id)
            .ok_or(CoreError::InvalidInput("drawing not found"))
    }

    fn unique_name(&self, base: &str, exclude: Option<&str>) -> String {
        for index in 1..10_000 {
            let candidate = if index == 1 {
                base.to_string()
            } else {
                format!("{base} {index}")
            };
            if exclude.is_some_and(|exclude| exclude.eq_ignore_ascii_case(&candidate)) {
                return candidate;
            }
            if !self.root.join(format!("{candidate}{EXTENSION}")).exists() {
                return candidate;
            }
        }
        base.into()
    }
}

/// massCode's empty Excalidraw document.
#[must_use]
pub fn empty_drawing_content() -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "type": "excalidraw",
        "version": 2,
        "source": "massCode",
        "elements": [],
        "appState": {
            "gridSize": null,
            "viewBackgroundColor": "#ffffff"
        },
        "files": {}
    }))
    .unwrap_or_else(|_| "{}".into())
        + "\n"
}

/// Extract line/freedraw strokes from Excalidraw JSON. Points are normalized to absolute canvas
/// coordinates; unsupported element types are ignored by the current editor but preserved only
/// when the file is not edited.
#[must_use]
pub fn parse_drawing_strokes(content: &str) -> Vec<DrawingStroke> {
    let Ok(document) = serde_json::from_str::<serde_json::Value>(content) else {
        return Vec::new();
    };
    document
        .get("elements")
        .and_then(serde_json::Value::as_array)
        .map(|elements| {
            elements
                .iter()
                .filter(|element| {
                    element
                        .get("type")
                        .and_then(serde_json::Value::as_str)
                        .and_then(DrawingElementKind::from_excalidraw)
                        .is_some()
                        && element
                            .get("isDeleted")
                            .and_then(serde_json::Value::as_bool)
                            != Some(true)
                })
                .filter_map(|element| {
                    let kind = DrawingElementKind::from_excalidraw(
                        element.get("type").and_then(serde_json::Value::as_str)?,
                    )?;
                    let x = element
                        .get("x")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32;
                    let y = element
                        .get("y")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32;
                    let element_text = element
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let points = if kind == DrawingElementKind::Text {
                        let width = element
                            .get("width")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32;
                        let height = element
                            .get("height")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32;
                        vec![[x, y], [x + width.max(1.0), y + height.max(20.0)]]
                    } else if matches!(
                        kind,
                        DrawingElementKind::Rectangle | DrawingElementKind::Ellipse
                    ) {
                        let width = element
                            .get("width")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32;
                        let height = element
                            .get("height")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32;
                        drawing_shape_points(kind, [x, y], [x + width, y + height])
                    } else {
                        element
                            .get("points")
                            .and_then(serde_json::Value::as_array)?
                            .iter()
                            .filter_map(|point| {
                                let pair = point.as_array()?;
                                Some([
                                    x + pair.first()?.as_f64()? as f32,
                                    y + pair.get(1)?.as_f64()? as f32,
                                ])
                            })
                            .collect::<Vec<_>>()
                    };
                    (points.len() >= 2).then(|| DrawingStroke {
                        kind,
                        points,
                        color: element
                            .get("strokeColor")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("#e6edf3")
                            .to_string(),
                        text: element_text,
                        fill: element
                            .get("backgroundColor")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("transparent")
                            .to_string(),
                        angle: element
                            .get("angle")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Rotate a point clockwise about `center` by `angle` radians, matching Excalidraw's
/// element rotation (screen coordinates: y grows downward, positive angles turn clockwise).
#[must_use]
pub fn rotate_point(point: [f32; 2], center: [f32; 2], angle: f32) -> [f32; 2] {
    if angle == 0.0 {
        return point;
    }
    let (sin, cos) = angle.sin_cos();
    let dx = point[0] - center[0];
    let dy = point[1] - center[1];
    [
        center[0] + dx * cos - dy * sin,
        center[1] + dx * sin + dy * cos,
    ]
}

/// The rotation pivot of an Excalidraw element: the center of its unrotated bounding box.
#[must_use]
pub fn points_center(points: &[[f32; 2]]) -> [f32; 2] {
    let min_x = points
        .iter()
        .map(|point| point[0])
        .fold(f32::INFINITY, f32::min);
    let max_x = points
        .iter()
        .map(|point| point[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = points
        .iter()
        .map(|point| point[1])
        .fold(f32::INFINITY, f32::min);
    let max_y = points
        .iter()
        .map(|point| point[1])
        .fold(f32::NEG_INFINITY, f32::max);
    [(min_x + max_x) / 2.0, (min_y + max_y) / 2.0]
}

/// Apply an element's Excalidraw rotation to its unrotated absolute points.
#[must_use]
pub fn rotated_points(points: &[[f32; 2]], angle: f32) -> Vec<[f32; 2]> {
    if angle == 0.0 {
        return points.to_vec();
    }
    let center = points_center(points);
    points
        .iter()
        .map(|point| rotate_point(*point, center, angle))
        .collect()
}

/// Extract embedded raster images from Excalidraw JSON, joining each `image` element with its
/// payload in the document's `files` map. Images without a resolvable payload are dropped.
#[must_use]
pub fn parse_drawing_images(content: &str) -> Vec<DrawingImage> {
    let Ok(document) = serde_json::from_str::<serde_json::Value>(content) else {
        return Vec::new();
    };
    let files = document
        .get("files")
        .cloned()
        .unwrap_or(serde_json::json!({}));
    document
        .get("elements")
        .and_then(serde_json::Value::as_array)
        .map(|elements| {
            elements
                .iter()
                .filter(|element| {
                    element.get("type").and_then(serde_json::Value::as_str) == Some("image")
                        && element
                            .get("isDeleted")
                            .and_then(serde_json::Value::as_bool)
                            != Some(true)
                })
                .filter_map(|element| {
                    let file_id = element
                        .get("fileId")
                        .and_then(serde_json::Value::as_str)?
                        .to_string();
                    let payload = files.get(&file_id)?;
                    let data_url = payload
                        .get("dataURL")
                        .and_then(serde_json::Value::as_str)?
                        .to_string();
                    if data_url.is_empty() {
                        return None;
                    }
                    Some(DrawingImage {
                        file_id,
                        x: element
                            .get("x")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32,
                        y: element
                            .get("y")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32,
                        width: element
                            .get("width")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32,
                        height: element
                            .get("height")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32,
                        mime: payload
                            .get("mimeType")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("image/png")
                            .to_string(),
                        data_url,
                        angle: element
                            .get("angle")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(0.0) as f32,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Serialize strokes and embedded images as a valid Excalidraw document.
#[must_use]
pub fn serialize_drawing_strokes(strokes: &[DrawingStroke], images: &[DrawingImage]) -> String {
    let elements = strokes
        .iter()
        .enumerate()
        .filter(|(_, stroke)| stroke.points.len() >= 2)
        .map(|(index, stroke)| {
            let min_x = stroke
                .points
                .iter()
                .map(|point| point[0])
                .fold(f32::INFINITY, f32::min);
            let min_y = stroke
                .points
                .iter()
                .map(|point| point[1])
                .fold(f32::INFINITY, f32::min);
            let max_x = stroke
                .points
                .iter()
                .map(|point| point[0])
                .fold(f32::NEG_INFINITY, f32::max);
            let max_y = stroke
                .points
                .iter()
                .map(|point| point[1])
                .fold(f32::NEG_INFINITY, f32::max);
            let points = stroke
                .points
                .iter()
                .map(|point| serde_json::json!([point[0] - min_x, point[1] - min_y]))
                .collect::<Vec<_>>();
            let mut element = serde_json::json!({
                "id": format!("stroke-{index}"),
                "type": stroke.kind.excalidraw_type(),
                "x": min_x,
                "y": min_y,
                "width": max_x - min_x,
                "height": max_y - min_y,
                "angle": stroke.angle,
                "strokeColor": stroke.color,
                "backgroundColor": stroke.fill,
                "fillStyle": "hachure",
                "strokeWidth": 2,
                "strokeStyle": "solid",
                "roughness": 0,
                "opacity": 100,
                "groupIds": [],
                "frameId": null,
                "roundness": null,
                "seed": index + 1,
                "version": 1,
                "versionNonce": index + 1,
                "isDeleted": false,
                "boundElements": null,
                "updated": 1,
                "link": null,
                "locked": false,
                "pressures": [],
                "simulatePressure": false,
                "lastCommittedPoint": null,
                "startArrowhead": null,
                "endArrowhead": if stroke.kind == DrawingElementKind::Arrow { serde_json::Value::String("arrow".into()) } else { serde_json::Value::Null }
            });
            if stroke.kind == DrawingElementKind::Text {
                if let Some(object) = element.as_object_mut() {
                    object.insert("text".into(), serde_json::Value::String(stroke.text.clone()));
                    object.insert("rawText".into(), serde_json::Value::String(stroke.text.clone()));
                    object.insert("fontSize".into(), serde_json::json!(20));
                    object.insert("fontFamily".into(), serde_json::json!(1));
                    object.insert("textAlign".into(), serde_json::json!("left"));
                    object.insert("verticalAlign".into(), serde_json::json!("top"));
                    object.insert("lineHeight".into(), serde_json::json!(1.25));
                    object.insert("containerId".into(), serde_json::Value::Null);
                    object.insert("originalText".into(), serde_json::Value::String(stroke.text.clone()));
                }
            } else if !matches!(stroke.kind, DrawingElementKind::Rectangle | DrawingElementKind::Ellipse)
                && let Some(object) = element.as_object_mut()
            {
                object.insert("points".into(), serde_json::Value::Array(points));
            }
            if stroke.kind != DrawingElementKind::Freedraw
                && let Some(object) = element.as_object_mut()
            {
                object.remove("pressures");
                object.remove("simulatePressure");
            }
            if matches!(
                stroke.kind,
                DrawingElementKind::Rectangle | DrawingElementKind::Ellipse
            ) && let Some(object) = element.as_object_mut()
            {
                object.remove("lastCommittedPoint");
            }
            if !matches!(
                stroke.kind,
                DrawingElementKind::Line | DrawingElementKind::Arrow
            ) && let Some(object) = element.as_object_mut()
            {
                object.remove("startArrowhead");
                object.remove("endArrowhead");
            }
            if stroke.kind == DrawingElementKind::Text
                && let Some(object) = element.as_object_mut()
            {
                object.remove("pressures");
                object.remove("simulatePressure");
                object.remove("lastCommittedPoint");
            }
            element
        })
        .collect::<Vec<_>>();
    let mut elements = elements;
    let mut files = serde_json::Map::new();
    for (index, image) in images.iter().enumerate() {
        if image.width <= 0.0 || image.height <= 0.0 || image.data_url.is_empty() {
            continue;
        }
        elements.push(serde_json::json!({
            "id": format!("image-{index}"),
            "type": "image",
            "x": image.x,
            "y": image.y,
            "width": image.width,
            "height": image.height,
            "angle": image.angle,
            "strokeColor": "transparent",
            "backgroundColor": "transparent",
            "fillStyle": "hachure",
            "strokeWidth": 2,
            "strokeStyle": "solid",
            "roughness": 0,
            "opacity": 100,
            "groupIds": [],
            "frameId": null,
            "roundness": null,
            "seed": index + 1,
            "version": 1,
            "versionNonce": index + 1,
            "isDeleted": false,
            "boundElements": null,
            "updated": 1,
            "link": null,
            "locked": false,
            "fileId": image.file_id,
            "status": "saved",
            "scale": [1, 1]
        }));
        files.insert(
            image.file_id.clone(),
            serde_json::json!({
                "mimeType": image.mime,
                "id": image.file_id,
                "dataURL": image.data_url,
                "created": 1
            }),
        );
    }
    serde_json::to_string_pretty(&serde_json::json!({
        "type": "excalidraw",
        "version": 2,
        "source": "massCode",
        "elements": elements,
        "appState": {
            "gridSize": null,
            "viewBackgroundColor": "#ffffff"
        },
        "files": files
    }))
    .unwrap_or_else(|_| empty_drawing_content())
        + "\n"
}

/// Render the locally editable subset as a standalone SVG document, embedding raster images
/// inline through their data URLs.
#[must_use]
/// excalidraw's default fillStyle is `hachure`: diagonal hand-drawn hatch lines clipped to the
/// shape rather than a solid fill. Clipping works on any polygon (rectangles, rounded corners,
/// ellipse approximations) by intersecting scan lines with every edge and pairing the hits
/// even-odd, so the fill inherits whatever geometry the stroke already uses.
pub fn hachure_segments(polygon: &[[f32; 2]], spacing: f32) -> Vec<Vec<[f32; 2]>> {
    if polygon.len() < 3 || spacing < 0.5 {
        return Vec::new();
    }
    // hatch direction down-right at 45° in screen space
    let d = [
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let n = [d[1], -d[0]];
    let cross = |u: [f32; 2], v: [f32; 2]| u[0] * v[1] - u[1] * v[0];
    let mut min_c = f32::INFINITY;
    let mut max_c = f32::NEG_INFINITY;
    for point in polygon {
        let c = point[0] * n[0] + point[1] * n[1];
        min_c = min_c.min(c);
        max_c = max_c.max(c);
    }
    let mut segments = Vec::new();
    let mut c = min_c + spacing * 0.5;
    while c < max_c && segments.len() < 400 {
        let origin = [n[0] * c, n[1] * c];
        let mut hits = Vec::new();
        for edge in polygon.windows(2) {
            let a = edge[0];
            let e = [edge[1][0] - a[0], edge[1][1] - a[1]];
            let denom = cross(d, e);
            if denom.abs() < 1e-6 {
                continue;
            }
            let rel = [a[0] - origin[0], a[1] - origin[1]];
            let t = cross(rel, e) / denom;
            let s = cross(rel, d) / denom;
            if (0.0..=1.0).contains(&s) {
                hits.push(t);
            }
        }
        hits.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        hits.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        for pair in hits.chunks_exact(2) {
            let start = [origin[0] + d[0] * pair[0], origin[1] + d[1] * pair[0]];
            let end = [origin[0] + d[0] * pair[1], origin[1] + d[1] * pair[1]];
            segments.push(vec![start, end]);
        }
        c += spacing;
    }
    segments
}

pub fn drawing_strokes_svg(strokes: &[DrawingStroke], images: &[DrawingImage]) -> String {
    drawing_strokes_svg_with_background(strokes, images, true)
}

/// `drawing_strokes_svg` with the backdrop optional: Excalidraw's image export
/// dialog offers exactly this as its background toggle.
pub fn drawing_strokes_svg_with_background(
    strokes: &[DrawingStroke],
    images: &[DrawingImage],
    background: bool,
) -> String {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for stroke in strokes {
        for point in rotated_points(&stroke.points, stroke.angle) {
            min_x = min_x.min(point[0]);
            min_y = min_y.min(point[1]);
            max_x = max_x.max(point[0]);
            max_y = max_y.max(point[1]);
        }
    }
    for image in images {
        let corners = [
            [image.x, image.y],
            [image.x + image.width, image.y],
            [image.x + image.width, image.y + image.height],
            [image.x, image.y + image.height],
        ];
        let center = [image.x + image.width / 2.0, image.y + image.height / 2.0];
        for corner in corners {
            let point = rotate_point(corner, center, image.angle);
            min_x = min_x.min(point[0]);
            min_y = min_y.min(point[1]);
            max_x = max_x.max(point[0]);
            max_y = max_y.max(point[1]);
        }
    }
    if !min_x.is_finite() {
        min_x = 0.0;
        min_y = 0.0;
        max_x = 800.0;
        max_y = 600.0;
    }
    let padding = 16.0;
    let x = min_x - padding;
    let y = min_y - padding;
    let width = (max_x - min_x + padding * 2.0).max(1.0);
    let height = (max_y - min_y + padding * 2.0).max(1.0);
    let mut body = String::new();
    for image in images {
        if image.width <= 0.0 || image.height <= 0.0 || image.data_url.is_empty() {
            continue;
        }
        let href = image
            .data_url
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;");
        if image.angle != 0.0 {
            let cx = image.x + image.width / 2.0;
            let cy = image.y + image.height / 2.0;
            let degrees = image.angle.to_degrees();
            body.push_str(&format!(
                "<g transform=\"rotate({degrees:.4} {cx:.2} {cy:.2})\"><image x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" href=\"{}\"/></g>\n",
                image.x, image.y, image.width, image.height, href
            ));
        } else {
            body.push_str(&format!(
                "<image x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" href=\"{}\"/>\n",
                image.x, image.y, image.width, image.height, href
            ));
        }
    }
    for stroke in strokes {
        if stroke.points.len() < 2 {
            continue;
        }
        let color = if stroke.color.starts_with('#') {
            stroke.color.clone()
        } else {
            "#ececf1".into()
        };
        if stroke.kind == DrawingElementKind::Text {
            let mut line_y = stroke.points[0][1] + 16.0;
            let transform = if stroke.angle != 0.0 {
                let center = points_center(&stroke.points);
                format!(
                    " transform=\"rotate({:.4} {:.2} {:.2})\"",
                    stroke.angle.to_degrees(),
                    center[0],
                    center[1]
                )
            } else {
                String::new()
            };
            for line in stroke.text.split('\n') {
                let escaped = line
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                body.push_str(&format!(
                    "<text x=\"{:.2}\" y=\"{line_y:.2}\" font-family=\"Virgil, cursive, sans-serif\" font-size=\"20\" fill=\"{color}\"{transform}>{escaped}</text>\n",
                    stroke.points[0][0]
                ));
                line_y += 25.0;
            }
            continue;
        }
        let points = rotated_points(&stroke.points, stroke.angle)
            .iter()
            .map(|point| format!("{:.2},{:.2}", point[0], point[1]))
            .collect::<Vec<_>>()
            .join(" ");
        if stroke.fill != "transparent"
            && matches!(
                stroke.kind,
                DrawingElementKind::Rectangle
                    | DrawingElementKind::Ellipse
                    | DrawingElementKind::Diamond
            )
        {
            // hachure fills like the canvas: clipped diagonal hatch lines in the fill color
            let fill_color = if stroke.fill.starts_with('#') {
                stroke.fill.clone()
            } else {
                color.clone()
            };
            for segment in hachure_segments(&rotated_points(&stroke.points, stroke.angle), 8.0) {
                let hatch = segment
                    .iter()
                    .map(|point| format!("{:.2},{:.2}", point[0], point[1]))
                    .collect::<Vec<_>>()
                    .join(" ");
                body.push_str(&format!(
                    "<polyline fill=\"none\" stroke=\"{fill_color}\" stroke-width=\"1\" points=\"{hatch}\"/>\n"
                ));
            }
        }
        body.push_str(&format!(
            "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" points=\"{points}\"/>\n"
        ));
    }
    let backdrop = if background {
        "<rect width=\"100%\" height=\"100%\" fill=\"#212121\"/>\n"
    } else {
        ""
    };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.2}\" height=\"{height:.2}\" viewBox=\"{x:.2} {y:.2} {width:.2} {height:.2}\">{backdrop}{body}</svg>\n"
    )
}

fn sanitize_drawing_name(name: &str) -> String {
    let name = name
        .chars()
        .filter(|ch| *ch as u32 > 0x1f)
        .collect::<String>()
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], " ");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_end_matches(['.', ' ']).trim();
    if name.is_empty() || name == "." || name == ".." {
        "Untitled".into()
    } else {
        name.into()
    }
}

/// Upstream `readLegacyFileViewport` in excalidrawHost.ts: viewport recovery from
/// the scene file's appState for drawings last edited by older massCode versions.
/// Returns `(scrollX, scrollY, zoom)` in upstream semantics.
#[must_use]
pub fn drawing_file_viewport(content: &str) -> Option<(f32, f32, f32)> {
    let data: serde_json::Value = serde_json::from_str(content).ok()?;
    let app_state = data.get("appState")?;
    let scroll_x = app_state.get("scrollX")?.as_f64()? as f32;
    let scroll_y = app_state.get("scrollY")?.as_f64()? as f32;
    let zoom = match app_state.get("zoom") {
        Some(serde_json::Value::Number(number)) => number.as_f64().unwrap_or(1.0) as f32,
        Some(serde_json::Value::Object(object)) => object
            .get("value")
            .and_then(|value| value.as_f64())
            .unwrap_or(1.0) as f32,
        _ => 1.0,
    };
    let zoom = if zoom > 0.0 { zoom } else { 1.0 };
    Some((scroll_x, scroll_y, zoom))
}
