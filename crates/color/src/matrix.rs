//! Matrices of colour, and how colours of one white are seen under another.

/// Rows of a matrix that makes three numbers of three.
pub(crate) type Matrix = [[f64; 3]; 3];

/// The white that profiles are about, as X, Y and Z (ICC.1:2022, 7.2.16): D50.
pub(crate) const D50: [f64; 3] = [0.9642, 1.0, 0.8249];

/// What the eye's three kinds of cone see, by Bradford's measurements (ICC.1:2022, annex E).
const BRADFORD: Matrix =
    [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];

pub(crate) fn times([a, b, c]: Matrix, v: [f64; 3]) -> [f64; 3] {
    let sum = |row: [f64; 3]| {
        let [x, y, z] = row;
        let [u, v, w] = v;
        x * u + y * v + z * w
    };
    [sum(a), sum(b), sum(c)]
}

fn turned([[a, b, c], [d, e, f], [g, h, i]]: Matrix) -> Matrix {
    [[a, d, g], [b, e, h], [c, f, i]]
}

/// First `second`, then `first`.
pub(crate) fn after(first: Matrix, second: Matrix) -> Matrix {
    turned(turned(second).map(|column| times(first, column)))
}

/// What undoes a matrix. `None` if nothing does, as where two colours are one.
pub(crate) fn undone([[a, b, c], [d, e, f], [g, h, i]]: Matrix) -> Option<Matrix> {
    let (x, y, z) = (e * i - f * h, f * g - d * i, d * h - e * g);
    let all = a * x + b * y + c * z;
    let own = [
        [x, c * h - b * i, b * f - c * e],
        [y, a * i - c * g, c * d - a * f],
        [z, b * g - a * h, a * e - b * d],
    ];
    let own = own.map(|row| row.map(|part| part / all));
    own.iter().flatten().all(|part| part.is_finite()).then_some(own)
}

/// What multiplies each of three numbers.
pub(crate) fn diagonal([a, b, c]: [f64; 3]) -> Matrix {
    [[a, 0.0, 0.0], [0.0, b, 0.0], [0.0, 0.0, c]]
}

/// Rows that each multiply one of three numbers.
fn scaled([a, b, c]: [f64; 3], [x, y, z]: Matrix) -> Matrix {
    [x.map(|own| own * a), y.map(|own| own * b), z.map(|own| own * c)]
}

/// From light of three colours to X, Y and Z under D50. Each colour and the white are given by their x and y.
pub(crate) fn of_primaries([red, green, blue, white]: [[f64; 2]; 4]) -> Option<Matrix> {
    let whole = |[x, y]: [f64; 2]| [x / y, 1.0, (1.0 - x - y) / y];
    let colours = turned([whole(red), whole(green), whole(blue)]);
    // As much of each as makes the white.
    let shares = times(undone(colours)?, whole(white));
    let to_xyz = turned(scaled(shares, turned(colours)));
    // As an eye that is used to one white sees what it saw under the other.
    let (here, there) = (times(BRADFORD, whole(white)), times(BRADFORD, D50));
    let [[a, b, c], [x, y, z]] = [there, here];
    let adapted = after(undone(BRADFORD)?, scaled([a / x, b / y, c / z], BRADFORD));
    let all = after(adapted, to_xyz);
    all.iter().flatten().all(|part| part.is_finite()).then_some(all)
}
