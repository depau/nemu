//! A picture for the camera of a phone.

/// One of the three planes of a picture in YUV 4:2:0, as Android and most webcams give them.
#[derive(Debug, Clone, Copy)]
pub struct Plane<'a> {
    pub data: &'a [u8],
    /// Bytes from one row, and from one value, to the next.
    pub row: usize,
    pub step: usize,
}

/// What a camera sees at a moment. Keeps its memory from one picture to the next.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CameraFrame {
    /// Width and height; 0 = no picture.
    pub size: [usize; 2],
    /// By how many degrees to turn it clockwise so that it stands upright: 0, 90, 180 or 270.
    pub rotation: u32,
    /// Brightness, a byte for each pixel.
    pub luma: Vec<u8>,
    /// U and V in turn for each two by two pixels, 128 = no colour (BT.601, full range).
    pub chroma: Vec<u8>,
}

impl CameraFrame {
    /// Take over a picture: Y, U and V. False, and nothing changes, if the planes are too short for this size, or
    /// the size or the rotation makes no sense.
    pub fn fill<'a>(&mut self, size: [usize; 2], rotation: u32, planes: [Plane<'a>; 3]) -> bool {
        let half = size.map(|n| n.div_ceil(2));
        let fits = |p: &Plane, [w, h]: [usize; 2]| {
            let last = (h - 1).checked_mul(p.row).and_then(|at| at.checked_add((w - 1).checked_mul(p.step)?));
            last.is_some_and(|at| at < p.data.len())
        };
        let [y, u, v] = &planes;
        if size.iter().any(|n| !(2..=8192).contains(n)) || !rotation.is_multiple_of(90) || rotation >= 360 || planes.iter().any(|p| p.step == 0) || !fits(y, size) || !fits(u, half) || !fits(v, half) {
            return false;
        }
        (self.size, self.rotation) = (size, rotation);
        self.luma.clear();
        self.chroma.clear();
        for at in (0..size[1]).map(|n| n * y.row) {
            if y.step == 1 {
                self.luma.extend_from_slice(&y.data[at..at + size[0]]);
            } else {
                self.luma.extend(y.data[at..].iter().step_by(y.step).take(size[0]));
            }
        }
        for row in 0..half[1] {
            let values = |p: Plane<'a>| p.data[row * p.row..].iter().step_by(p.step).take(half[0]);
            self.chroma.extend(values(*u).zip(values(*v)).flat_map(|(&u, &v)| [u, v]));
        }
        true
    }

    /// Bars in eight colours, from white to black, above steps of grey, with a dark square at the top left.
    pub fn test_picture() -> Self {
        let [w, h] = [600, 800];
        let luma = (0..w * h).map(|i| match (i % w, i / w) {
            (x, y) if x < 60 && y < 60 => 40,
            (x, y) if y < 600 => [255, 226, 179, 150, 105, 76, 29, 0][x * 8 / w],
            (x, _) => (x * 8 / w * 36) as u8,
        });
        let colours = [[128, 128], [0, 149], [171, 0], [44, 21], [212, 235], [85, 255], [255, 107], [128, 128]];
        let colour = |i: usize| {
            let (x, y) = (i % (w / 2) * 2, i / (w / 2) * 2);
            if y < 600 && (x >= 60 || y >= 60) { colours[x * 8 / w] } else { [128; 2] }
        };
        CameraFrame { size: [w, h], rotation: 0, luma: luma.collect(), chroma: (0..w * h / 4).flat_map(colour).collect() }
    }

    /// Forget the picture, but keep the memory.
    pub fn clear(&mut self) {
        self.size = [0; 2];
        self.luma.clear();
        self.chroma.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Android gives U and V often as two views of the same memory, one byte apart, and the last row
    /// ends with its last value.
    #[test]
    fn takes_planes_with_gaps_and_refuses_short_ones() {
        let luma: Vec<u8> = (0..14).collect(); // 4 x 2, rows of 10
        let both = [1, 2, 3, 4];
        let planes = |n: usize| {
            [Plane { data: &luma[..n], row: 10, step: 1 }, Plane { data: &both, row: 6, step: 2 }, Plane { data: &both[1..], row: 6, step: 2 }]
        };
        let mut frame = CameraFrame::default();
        assert!(frame.fill([4, 2], 90, planes(14)));
        assert_eq!(frame.luma, [0, 1, 2, 3, 10, 11, 12, 13]);
        assert_eq!(frame.chroma, both);
        let before = frame.clone();
        assert!(!frame.fill([4, 2], 0, planes(13)));
        assert!(!frame.fill([4, 2], 45, planes(14)));
        assert!(!frame.fill([4, 0], 0, planes(14)));
        assert!(!frame.fill([6, 2], 0, planes(14)));
        assert_eq!(frame, before);
    }
}
