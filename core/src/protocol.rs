#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundKind {
    MouseLeft = 0,
    MouseMiddle = 1,
    MouseWheel = 2,
    MouseRight = 3,
    MouseSideBack = 4,
    MouseSideForward = 5,
    MouseLeftUp = 8,
    MouseMiddleUp = 9,
    MouseRightUp = 10,
    KeyNormal = 16,
    KeyTab = 17,
    KeyCaps = 18,
    KeyShift = 19,
    KeyCtrl = 20,
    KeyAlt = 21,
    KeyEnter = 22,
    KeyEscape = 23,
    PenTap = 32,
    PenStroke = 33,
    KeyR1 = 40,
    KeyR2 = 41,
    KeyR3 = 42,
    KeyR4 = 43,
    KeySpace = 44,
    KeyBackspace = 45,
    KeyShiftUp = 46,
    KeyCtrlUp = 47,
    KeyAltUp = 48,
}

pub const CLIENT_EVENT_SIZE: usize = 2;
pub const SERVER_EVENT_SIZE: usize = 3;
pub const MAX_CLIENT_FRAME_EVENTS: usize = 32;
pub const MAX_TEXT_FRAME_BYTES: usize = 1024;
pub const CODE_ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub const CODE_LENGTH: usize = 6;
