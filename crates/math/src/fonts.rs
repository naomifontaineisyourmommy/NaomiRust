//! The TeX fonts the formulas are drawn with (`tmath_fonts.qrc`).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use ttf_parser::Face;

fn bytes(path: &str) -> Option<&'static [u8]> {
    macro_rules! files {
        ($($name:literal),* $(,)?) => {
            match path {
                $($name => Some(
                    include_bytes!(concat!("../../../assets/math/", $name)).as_slice(),
                ),)*
                _ => None,
            }
        };
    }
    files!(
        "base/cmex10.ttf",
        "base/cmmi10.ttf",
        "base/cmmib10.ttf",
        "euler/eufb10.ttf",
        "euler/eufm10.ttf",
        "latin/bi10.ttf",
        "latin/bx10.ttf",
        "latin/cmr10.ttf",
        "latin/i10.ttf",
        "latin/optional/cmbx10.ttf",
        "latin/optional/cmbxti10.ttf",
        "latin/optional/cmss10.ttf",
        "latin/optional/cmssbx10.ttf",
        "latin/optional/cmssi10.ttf",
        "latin/optional/cmti10.ttf",
        "latin/optional/cmtt10.ttf",
        "latin/r10.ttf",
        "latin/sb10.ttf",
        "latin/sbi10.ttf",
        "latin/si10.ttf",
        "latin/ss10.ttf",
        "latin/tt10.ttf",
        "maths/cmbsy10.ttf",
        "maths/cmsy10.ttf",
        "maths/msam10.ttf",
        "maths/msbm10.ttf",
        "maths/optional/dsrom10.ttf",
        "maths/rsfs10.ttf",
        "maths/special.ttf",
        "maths/stmary10.ttf",
    )
}

/// The font by its number in tmath's tables, read once.
pub fn tex(id: i32) -> Option<&'static Face<'static>> {
    type Faces = HashMap<i32, Option<&'static Face<'static>>>;
    static FACES: LazyLock<Mutex<Faces>> = LazyLock::new(Default::default);
    let mut faces = FACES.lock().unwrap_or_else(|e| e.into_inner());
    *faces.entry(id).or_insert_with(|| {
        let info = tmath::tables::FONTS.get(usize::try_from(id).ok()?)?;
        let path = info.path.strip_prefix("res/fonts/")?;
        let face = Face::parse(bytes(path)?, 0).ok()?;
        Some(Box::leak(Box::new(face)))
    })
}

/// The words inside of formulas (`\\text`) that TeX's fonts don't have: the
/// app's font.
pub fn text(bold: bool) -> &'static Face<'static> {
    static FACES: LazyLock<[Face<'static>; 2]> = LazyLock::new(|| {
        let parse = |b: &'static [u8]| Face::parse(b, 0).expect("a bundled font");
        [
            parse(include_bytes!("../../../assets/fonts/OpenSans-Regular.ttf")),
            parse(include_bytes!(
                "../../../assets/fonts/OpenSans-SemiBold.ttf"
            )),
        ]
    });
    &FACES[usize::from(bold)]
}
