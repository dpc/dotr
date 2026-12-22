//! Public library behavior with an explicit state directory.
use std::fs;

use dotr::Dotr;

#[test]
fn a_checkout_inside_home_cannot_overwrite_itself() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let home = root.path().canonicalize()?;
    let src = home.join("checkout");
    fs::create_dir(&src)?;
    fs::write(src.join("config"), "original")?;
    let dotr = Dotr::new()
        .set_state_dir(Some(home.join("state")))
        .set_force();
    dotr.install(&src, &home)?;
    assert_eq!(fs::read(home.join("config"))?, b"original");
    fs::create_dir(src.join("checkout"))?;
    fs::write(src.join("checkout/config"), "overlap")?;
    assert!(dotr.install(&src, &home).is_err());
    assert!(dotr.uninstall(&src, &home).is_err());
    assert_eq!(fs::read(src.join("config"))?, b"original");
    Ok(())
}
