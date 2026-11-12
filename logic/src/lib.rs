//! UI와 플랫폼에 묶이지 않는 순수 로직. 예전 main.js, changelog.js, seat-returns.js, style.css의 규칙을 옮겼다.
//! 시계, 파일, 전역 상태를 쓰지 않으므로 어느 플랫폼에서나 `cargo test -p cloudroom-logic`으로 검증한다.
pub mod account;
pub mod changelog;
pub mod chat;
pub mod chat_rules;
pub mod chat_scroll;
pub mod fields;
pub mod format;
pub mod layout;
pub mod links;
pub mod palette;
pub mod room;
pub mod seat_returns;
pub mod session;
pub mod settings;
pub mod sounds;
pub mod startup;
