use crate::types::OcrTextLine;

// A detector crop is not necessarily a visual line. Joining horizontal
// fragments before speaker stripping prevents "filtr!" in a continuation
// crop from becoming a speaker name, and keeps tracking stable when boxes split.
pub(super) fn merge(lines: &mut Vec<OcrTextLine>) {
    // Assemble left to right even when detector boxes have slightly different
    // top edges. Reading-order sorting alone can put a middle fragment last.
    lines.sort_by(|a, b| match (a.bbox, b.bbox) {
        (Some(a), Some(b)) => a[0].total_cmp(&b[0]),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    let mut rows: Vec<OcrTextLine> = Vec::with_capacity(lines.len());
    for line in lines.drain(..) {
        let row = rows.iter_mut().find_map(|row| {
            let a = row.bbox?;
            let b = line.bbox?;
            same_row(row, &line).then_some((row, a, b))
        });
        if let Some((row, a, b)) = row {
            let a_len = row.text.chars().count() as f32;
            let b_len = line.text.chars().count() as f32;
            row.confidence = (row.confidence * a_len + line.confidence * b_len) / (a_len + b_len);
            row.text = format!("{} {}", row.text.trim(), line.text.trim());
            row.bbox = Some([
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]);
        } else {
            rows.push(line);
        }
    }
    *lines = rows;
    super::sort_reading_order(lines);
}

fn same_row(a: &OcrTextLine, b: &OcrTextLine) -> bool {
    let (Some(a_box), Some(b_box)) = (a.bbox, b.bbox) else {
        return false;
    };
    if a.text.trim().is_empty()
        || b.text.trim().is_empty()
        || a.text_unstripped.is_some()
        || b.text_unstripped.is_some()
    {
        return false;
    }
    let a_height = a_box[3] - a_box[1];
    let b_height = b_box[3] - b_box[1];
    let overlap = a_box[3].min(b_box[3]) - a_box[1].max(b_box[1]);
    a_height > 0.0
        && b_height > 0.0
        && overlap >= 0.5 * a_height.max(b_height)
        && (a_box[2] <= b_box[0] || b_box[2] <= a_box[0])
}

#[cfg(test)]
mod tests;
