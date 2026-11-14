# Cloudroom GPUI 클라이언트 (`app/`)

Tauri + WebView로 만든 데스크톱 클라이언트(`client/`)를 [GPUI](https://www.gpui.rs/)로 다시 만든 것입니다. 화면과 동작은 옛 클라이언트를 그대로 따르고, 더 빠르고 가볍게(CPU, 메모리) 만드는 것이 목표입니다. 대상은 Windows와 macOS입니다.

아직 옮기는 중입니다. 모든 화면과 플랫폼 기능이 들어와 있지만 실제 앱에서 손으로 확인할 것과 전환(cutover)이 남아 있어서, 배포되는 클라이언트는 여전히 `client/`입니다. 진행 상황은 [PLAN.md](../PLAN.md), 구조 개선 작업은 [PLAN-architecture.md](../PLAN-architecture.md)에 있습니다.

## 옛 클라이언트와의 관계

| | `client/` (Tauri) | `app/` (GPUI) |
| --- | --- | --- |
| 화면 | WebView 안의 `main.js` + `style.css` | Rust로 직접 그림 (`gpui-kit` 0.9) |
| 화면 로직 | `main.js` | `logic/` (`cloudroom-logic`): 시계, I/O, 플랫폼 의존이 없는 리듀서와 규칙 |
| 백엔드 | `client/src-tauri` | `core/` (`cloudroom-core`): 네트워크, 소리, 입력 감지, 업데이트, 설정 파일. Tauri 없이 같은 코드를 옮긴 것 |
| 패키지 | `cloudroom` | `cloudroom-app` (실행 파일 `cloudroom-app`, 설치하면 `Cloudroom.exe`) |
| 빌드 도구 | Node, Vite, Tauri CLI | cargo만 |
| 배포 도구 | `client/scripts/*.mjs` | `tools/package` (`cloudroom-package`) |

- 옛 클라이언트에서 바로 넘어올 수 있게 번들 ID(`com.cloudroom.desktop`), `settings.json`의 키 이름, 업데이트 파일 이름과 버전 JSON 모양, 중복 실행 잠금, 시스템 시작 항목을 그대로 씁니다. 그래서 두 클라이언트는 같은 설정을 읽고, 동시에 켜지지 않습니다.
- 리소스는 복사하지 않고 `client/`의 것을 씁니다. 소리(`client/resources/sounds`), 이모지(`client/assets/emoji_*`), 아이콘, 단어 목록, `client/changelog.yaml`이 빌드할 때 실행 파일 안에 들어갑니다(`build.rs`, `include_str!`). 전환 전에는 `client/` 폴더를 지우면 빌드되지 않습니다.
- 소스 주석의 `main.js L1124`, `css L418` 같은 표시는 옮겨 온 원래 코드의 위치입니다.

## 빌드와 실행

Rust(edition 2024)가 필요합니다. Windows는 MSVC 빌드 도구와 Windows SDK, macOS는 Xcode Command Line Tools가 있어야 합니다. Node는 필요 없습니다. 명령은 모두 저장소 뿌리에서 실행합니다.

```sh
cargo run -p cloudroom-app                    # 디버그 빌드로 실행
cargo run -p cloudroom-package -- dev         # 개발 빌드: git 해시를 넣어 빌드하고 실행
cargo run -p cloudroom-package -- win --out release-gpui  # Velopack 배포용 빌드 -> release-gpui
CLOUDROOM_VELOPACK_FEED=https://서버주소/downloads/velopack/ cargo run -p cloudroom-package -- win --out release-gpui # Velopack 배포용 빌드 (부분 업데이트 Delta 포함) -> release-gpui
```

- 실행 파일은 **실제 설정**(`%LOCALAPPDATA%\Cloudroom\settings.json`, macOS는 `~/Library/Application Support/Cloudroom/`)을 읽고 거기 적힌 **실제 서버**에 붙습니다. 따로 떼어 놓고 실행하려면 환경 변수 `CLOUDROOM_HOME`에 빈 폴더를 주고 그 안에 `settings.json`을 둡니다.
- 디버그 빌드는 중복 실행 잠금의 이름이 달라서 설치된 Cloudroom 옆에서 켤 수 있습니다. 릴리스(`dist`) 빌드는 설치된 앱과 잠금을 함께 씁니다.
- 소리를 고쳐 가며 들어 볼 때는 `CLOUDROOM_RESOURCES`에 `sounds` 폴더가 든 폴더를 주면 실행 파일에 든 것 대신 그 폴더를 읽습니다.
- Windows에서 예제를 한꺼번에 빌드할 때는 `-j 2`에서 `-j 4`를 붙입니다. 디버그 실행 파일 여러 개를 동시에 링크하면 메모리가 모자랄 수 있습니다.

## 배포 파일 만들기

```sh
cargo run -p cloudroom-package -- win   # Cloudroom64Setup.exe, client-version.json
cargo run -p cloudroom-package -- mac   # Cloudroom.app, Cloudroom.dmg, Cloudroom.app.tar.gz, client-version-mac.json
```

결과는 `release-gpui/`에 생깁니다(`--out <폴더>` 또는 `CLOUDROOM_RELEASE_DIR`로 변경). 파일 이름과 형식이 옛 것과 같아서 서버의 데이터 폴더에 그대로 올리면 됩니다. Windows 설치 프로그램은 `installer/`의 것을 그대로 쓰고, macOS는 ad-hoc 서명만 하며 빌드한 Mac의 아키텍처용만 만듭니다.

버전은 `app/Cargo.toml`의 `version`입니다.

## 구조

```
logic/  규칙과 상태 (리듀서)  ──┐
                               ├──  app/  화면과 그 둘을 잇는 호스트
core/   백엔드               ──┘
```

`app/`은 라이브러리(`src/lib.rs`)와 얇은 실행 파일(`src/main.rs`)로 나뉘어 있어서 예제와 테스트가 같은 모듈을 씁니다.

| 위치 | 하는 일 |
| --- | --- |
| `src/main.rs` | 중복 실행 확인, `core` 시작, 창 열기, 셸 붙이기 |
| `src/host.rs`, `src/host/` | 호스트. `logic`의 리듀서(시작, 계정, 세션)를 돌리고 그 효과를 백엔드 호출로 바꿉니다. 백엔드는 `Backend` 트레이트(`host/backend.rs`) 뒤에 있어서 테스트에서는 받아 적는 구현으로 바꿉니다. 화면에는 `HostEvent`와 그릴 값(`host/view.rs`)만 내줍니다 |
| `src/root.rs` | 창의 뿌리 화면. 호스트를 보고 입력 단계, 홈, 구름 중 하나를 그립니다 |
| `src/layers.rs` | 화면 위에 얹는 층(설정, 확인 창, 프로필, 알림)의 순서, 닫는 규칙, 키보드 초점 |
| `src/prompt.rs`, `src/home.rs`, `src/session.rs`, `src/session/` | 계정 입력 카드, 홈 화면, 구름 화면(참가자, 채팅, 프로필, 메뉴) |
| `src/settings.rs`, `src/settings/` | 설정 화면과 다섯 탭 |
| `src/changelog.rs`, `src/emoji_picker.rs`, `src/overlay.rs` | 변경사항 창, 이모지 고르기, 업데이트 팝업과 개발 빌드 표시 |
| `src/ui/` | 공용 부품: 버튼, 입력란, 스위치, 슬라이더, 드롭다운, 모달, 토스트, 툴팁, 스크롤, 애니메이션 |
| `src/sky.rs`, `src/shadow.rs`, `src/svgpath.rs`, `src/theme.rs` | 하늘과 구름 그리기, 구름 그림자, 테마 팔레트 |
| `src/shell.rs`, `src/shell/windows.rs` | 플랫폼 셸: 트레이(메뉴 막대), 닫기와 숨기기, Dock, 시스템과 함께 실행, 중복 실행 막기, 창 크기 제한 |
| `src/assets.rs`, `src/embedded.rs`, `src/emoji.rs`, `src/chat_icons.rs`, `src/notices.rs` | 실행 파일에 넣은 리소스, 이모지 그림, 알림 아이콘, 한 번만 보여 주는 안내 |
| `build.rs` | 소리와 이모지 파일을 실행 파일에 넣을 표를 만들고, Windows 아이콘과 매니페스트를 붙입니다 |
| `examples/` | `gallery_*` 부품과 화면을 장면별로 그려 찍는 갤러리, `e2e_*` 끝에서 끝까지 점검, `soak` 측정용, `spike_*` 초기 실험(버려도 되는 코드). 공용 도구는 `examples/common/mod.rs` |
| `tests/` | 창 없이 호스트를 돌리는 테스트(`host.rs`)와 층 테스트(`layers.rs`). 받아 적는 백엔드는 `tests/support/` |

## 테스트

```sh
cargo test -p cloudroom-logic              # 규칙과 리듀서
cargo test -p cloudroom-app --lib          # app 단위 테스트
cargo test -p cloudroom-app --test host    # 호스트 (가짜 백엔드, 가짜 시계)
cargo test -p cloudroom-app --test layers  # 층
```

끝에서 끝까지 점검은 스크립트 하나로 돌립니다. 점검마다 빈 앱 폴더와 로컬 서버(포트 58231)를 만들어 쓰므로 실제 설정과 서버는 건드리지 않습니다. 도는 동안 창이 잠깐씩 뜨고, 확인이 하나라도 실패하면 종료 코드 1로 끝납니다. 저장 폴더를 주면 장면별 PNG가 남습니다.

```sh
powershell -ExecutionPolicy Bypass -File tools\e2e.ps1 [저장폴더]   # Windows
tools/e2e.sh [저장폴더]                                             # macOS
```

예제를 하나만 직접 돌릴 때는 `CLOUDROOM_HOME`을 빈 폴더로 두고, 그 안의 `settings.json`이 로컬 서버를 가리키게 합니다. 자세한 조건은 [PLAN.md](../PLAN.md)의 "Crates today"에 있습니다.

옛 클라이언트와의 성능 비교는 `tools/bench.ps1`(Windows)로 합니다. 이 스크립트는 e2e와 달리 실제 실행 파일을 켜서 실제 설정과 서버를 씁니다.

## 지킬 것

- 주석과 커밋 메시지는 한국어로, 주석은 짧게 한 줄로 씁니다.
- 똑같은 픽셀이 아니라 충실한 재현이 기준입니다. 글꼴, 가장자리, 그림자의 작은 차이는 받아들입니다.
- 배치는 flexbox로 합니다. 절대 좌표는 하늘과 구름처럼 디자인이 정말 자유 배치인 곳에만 씁니다.
- 규칙은 `logic/`에, 플랫폼과 I/O는 `core/`에 두고 `app/`은 그리기와 연결만 맡습니다.
- 사람이 보지 않는 자동 작업에서는 실제 실행 파일이나 배포된 앱을 켜지 않습니다. 실제 설정과 서버를 쓰고, macOS에서는 권한 창이 뜰 수 있습니다. 예제와 e2e 스크립트를 씁니다.
