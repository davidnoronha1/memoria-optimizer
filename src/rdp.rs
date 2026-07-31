fn perpendicular_distance(point: (f32, f32), start: (f32, f32), end: (f32, f32)) -> f32 {
    let (x, y) = point;
    let (x1, y1) = start;
    let (x2, y2) = end;

    // If start and end points are the same, return distance to that point
    if x1 == x2 && y1 == y2 {
        return ((x - x1).powi(2) + (y - y1).powi(2)).sqrt();
    }

    // Calculate perpendicular distance using the formula:
    // distance = |ax + by + c| / sqrt(a² + b²)
    let numerator = ((y2 - y1) * x - (x2 - x1) * y + x2 * y1 - y2 * x1).abs();
    let denominator = ((y2 - y1).powi(2) + (x2 - x1).powi(2)).sqrt();

    numerator / denominator
}

/// Ramer-Douglas-Peucker algorithm for curve simplification
pub fn douglas_peucker(points: &[(f32, f32)], epsilon: f32) -> Vec<(f32, f32)> {
    // Base case: if we have less than 3 points, return all points
    if points.len() < 3 {
        return points.to_vec();
    }

    // Find the point with the maximum distance from the line
    let mut max_distance = 0.0_f32;
    let mut index = 0;
    
    for i in 1..points.len() - 1 {
        let distance = perpendicular_distance(points[i], points[0], points[points.len() - 1]);
        if distance > max_distance {
            max_distance = distance;
            index = i;
        }
    }

    // If the maximum distance is greater than epsilon, recursively simplify
    if max_distance > epsilon {
        // Recursively call algorithm on both parts
        let mut result1 = douglas_peucker(&points[0..=index], epsilon);
        let mut result2 = douglas_peucker(&points[index..], epsilon);

        // Remove the duplicate point and combine results
        result1.pop();
        result1.extend(result2);
        result1
    } else {
        // If all points are within epsilon distance, return only the endpoints
        vec![points[0], points[points.len() - 1]]
    }
}