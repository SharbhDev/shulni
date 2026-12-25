use sn_flagship::core::protocol::{GAME_ID_METRO, GAME_ID_VAULT, RC_INVALID_GAME, RC_OK};
use sn_flagship_sys::{
    flagship_cmd_ptr, flagship_init, flagship_input_ptr, flagship_render, flagship_resize,
    flagship_tick,
};

#[test]
fn boundary_dimensions_and_invalid_game_preserve_safety() {
    assert_eq!(flagship_init(0, 20_812, 0, 0, 0), RC_INVALID_GAME);
    assert_eq!(flagship_init(GAME_ID_METRO, 20_812, 0, 0, 0), RC_OK);
    assert_eq!(flagship_resize(99999, 99999), RC_OK);
    assert_eq!(flagship_tick(u32::MAX), RC_OK);
    let len = flagship_render();
    assert!(len > 100 && len < 0xFFFF_0000);
    assert!(!flagship_cmd_ptr().is_null());
    assert!(!flagship_input_ptr().is_null());
    assert_eq!(flagship_init(GAME_ID_VAULT, 20_812, 800, 600, 0), RC_OK);
    assert!(flagship_render() > 100);
}
