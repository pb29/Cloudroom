# Cloudroom

여러 사람이 한 세션에 들어와 서로의 키보드·마우스 입력 소리를 공유하는 프로그램입니다.
서버와 데스크톱 클라이언트는 Rust 기반이며, 데스크톱 UI는 Tauri를 사용합니다. Android 클라이언트는 Kotlin + Jetpack Compose로 구현합니다.
키보드의 입력은 열 단위만 인식하고 어떤 글자를 눌렀는지는 서버나 다른 사용자에게 전달되지 않습니다.

## 구성

- `server` Rust HTTP/WebSocket 서버, 계정 관리 및 세션 중계
- `client` Rust + Tauri 데스크톱 클라이언트와 소리·단어 리소스
- `client-apk` Android 클라이언트, APK 빌드와 실기기 테스트. [사용법](client-apk/README.md) · [Windows 기능 이식 상태](client-apk/FEATURES.md)
- `tools/make_sounds.py`, `tools/make_icon.py` 클라이언트 리소스 생성 도구

## 서버 실행

```
docker compose up -d --build
```

- 컨테이너 내부 포트는 8080이며 Docker Compose는 호스트의 8008 포트를 사용합니다. 계정과 업데이트 파일은 컨테이너의 `/data`에 저장되며, `docker-compose.yml`의 `volumes`로 호스트 폴더에 연결합니다.
- 바인드 마운트를 쓰려면 호스트 폴더 소유자를 컨테이너 사용자(UID 1654)로 맞추세요: `chown -R 1654:1654 <호스트 데이터 폴더>`
- 확인: `http://서버:8008/health`

### nginx
```
location / {
    proxy_pass http://127.0.0.1:8008;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $connection_upgrade;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_read_timeout 3600s;
}
```

`http` 블록에 `map $http_upgrade $connection_upgrade { default upgrade; '' close; }`가 필요합니다. Compose는 8008 포트를 모든 인터페이스에 공개하며 `CLOUDROOM_TRUST_PROXY=1`로 설정되어 있습니다. 이 설정에서는 신뢰할 수 있는 리버스 프록시만 서버에 접근할 수 있도록 방화벽을 구성하세요. 프록시 없이 포트를 직접 공개할 경우 `CLOUDROOM_TRUST_PROXY=0`으로 바꾸세요. 프록시 뒤에서 `0`이면 모든 사용자가 같은 IP로 보여 가입이 시간당 10회로 묶입니다.

### 환경 변수

- `CLOUDROOM_MAX_ROOM_SIZE` 세션당 최대 인원
- `CLOUDROOM_MAX_ROOMS` 동시 세션 수
- `CLOUDROOM_MAX_CONNECTIONS` 동시 접속 수
- `CLOUDROOM_TRUST_PROXY` 0 또는 1
- `CLOUDROOM_DATA` 계정(`accounts.json`)과 업데이트 파일(`client-version.json`, `client-version-mac.json`, `downloads/`)을 저장하는 폴더. 기본값은 서버 실행 파일 옆 `data/`이며 Docker 이미지에서는 `/data`

- 개발 빌드를 구분하려면 `client`에서 `npm run build:dev`를 실행하세요. 실행 중인 Cloudroom을 닫고 빌드한 뒤 바로 실행합니다.
- 현재 git 해시가 설정 화면의 버전 위에 `jq2dc1k`처럼 표시됩니다. 커밋하지 않은 변경이 있으면 `-dirty` 포함. 해시에 커서를 올리면 빌드한 지 얼마나 지났는지와 빌드한 시각이 보입니다.
- 배포 파일은 만들지 않으며, `tauri build` 옵션은 `npm run build:dev -- --bundles app,dmg`처럼 `--` 뒤에 적습니다.

## Windows 클라이언트 빌드

Rust 및 MSVC 설치가 필요합니다. Command Prompt에서 실행합니다.

```bat
cd Cloudroom\client
call "<Visual Studio 설치 경로>\VC\Auxiliary\Build\vcvarsall.bat" amd64
npm install
npm run tauri build
```
- 특정 MSVC 툴셋이 필요하면 `vcvarsall.bat`에 `-vcvars_ver=<버전>`을 붙이고, `echo %INCLUDE%`로 환경이 잡혔는지 확인합니다.
- node module 오류 발생 시 `node_modules` 폴더 삭제 후 `npm install`. (다른 OS에서 받은 `node_modules`는 쓸 수 없습니다.)

### 빌드 문제 해결

- `windows.h: no include path set` 또는 `Cannot open include file: 'excpt.h'`: MSVC 환경이 잡히지 않은 것입니다. Start 메뉴의 **Developer Command Prompt**(또는 Developer PowerShell)에서 빌드하거나 위의 `vcvarsall.bat`을 먼저 호출하세요. 폴더만 Visual Studio 설치 위치로 옮긴다고 환경이 잡히지는 않습니다. 로그에 `VCINSTALLDIR = None`, `VCToolsVersion = None`이 보이면 이 경우입니다.
- `echo %INCLUDE%`에 `VC\Tools\MSVC\<버전>\include`가 없으면 Visual Studio Installer에서 **C++를 사용한 데스크톱 개발**, MSVC x64/x86 빌드 도구, Windows SDK가 설치되어 있는지 확인하고 복구하세요.
- `'tauri'은(는) 내부 또는 외부 명령...`: `client`에서 `npm install`을 하지 않았거나 다른 폴더에서 실행한 것입니다.
- Tauri는 Microsoft Edge WebView2가 필요합니다. 대부분의 Windows 10/11에는 이미 있습니다. 설치 프로그램도 같은 WebView2로 화면을 그립니다. (앱 단독 실행 파일은 `target
elease\cloudroom.exe`에 생성됩니다.)
- 개발 실행은 `client`에서 `npm install` 후 `npm run tauri dev`입니다. 감시 빌드의 첫 출력이 완료된 뒤 Vite가 빌드 파일 서버를 열고, Tauri가 서버 준비를 확인한 다음 앱을 실행합니다. 서버 주소는 `http://127.0.0.1:1420/`입니다. 파일을 저장하면 빌드 완료 후 화면이 자동 새로고침되므로 앱 재실행이나 수동 빌드는 필요 없습니다. 감시 빌드는 기존 파일을 유지합니다. 기존 Vite HMR 방식은 `npm run dev:live`로 실행할 수 있습니다.

## macOS 클라이언트 빌드

Rust와 Xcode Command Line Tools(`xcode-select --install`)가 필요합니다.

```sh
cd Cloudroom/client
npm install
npm run release:mac
```

- macOS 설정은 `client/src-tauri/tauri.macos.conf.json`이 `tauri.conf.json` 위에 덮어씁니다(번들 대상 `app`, `dmg`, macOS 아이콘). 앱 번들에는 `assets/icon/cloudroom-icon-macos.icns`, 창 아이콘에는 PNG가 쓰이므로 둘 다 있어야 합니다. 아이콘을 바꾸면 `npx tauri icon assets/icon/cloudroom-icon-macos.png -o <임시 폴더>`로 만든 `icon.icns`를 `assets/icon/cloudroom-icon-macos.icns`로 복사하세요. 메뉴 막대 아이콘은 `assets/cloud_menubar.png`(투명 배경의 구름 모양, 템플릿 이미지)를 씁니다. 메뉴 막대에서는 높이 18pt로 줄여 보이므로 모양에 여백 없이 **높이 36px**(@2x)로 만드는 것이 알맞습니다.
- Apple 개발자 서명·공증 없이 ad-hoc 서명(`signingIdentity: "-"`)만 합니다. 다른 Mac에서 받은 앱은 처음 실행 시 Gatekeeper에 막히므로 **시스템 설정 > 개인정보 보호 및 보안**에서 실행을 허용하거나 `xattr -dr com.apple.quarantine /Applications/Cloudroom.app`을 실행하세요.
- 전역 키보드·마우스 감지를 위해 **시스템 설정 > 개인정보 보호 및 보안**의 **손쉬운 사용**(또는 **입력 모니터링**)에서 Cloudroom을 허용해야 합니다. ad-hoc 서명이라 다시 빌드하면 권한이 풀릴 수 있으니, 그때는 목록에서 지우고 다시 추가하세요.
- 기본은 빌드하는 Mac의 아키텍처용입니다. Intel + Apple Silicon 유니버설 빌드는 `rustup target add x86_64-apple-darwin aarch64-apple-darwin` 후 `npx tauri build --bundles app,dmg --target universal-apple-darwin && node scripts/make-mac-release.mjs`로 만듭니다.

## 배포용 빌드
`client`에서 `npm run release`를 실행하면 `client/release`(`--out` 옵션 또는 `CLOUDROOM_RELEASE_DIR`로 변경 가능)에 `Cloudroom64Setup.exe`와 `client-version.json`(버전, sha256, 다운로드 경로)이 생성됩니다. Windows 전용입니다.

- 설치 프로그램은 `installer/` 폴더의 Rust 프로그램(`cloudroom-installer`)에 압축한 앱을 붙여서 만듭니다. 실행하면 [설치] 버튼이 있는 작은 창이 나오고, 설치 중에는 버튼이 진행 막대로 바뀌며, 끝나면 [실행]이 나옵니다. [실행]을 누르면 앱을 켜고 설치 프로그램 파일은 자동으로 삭제됩니다.
- 설치 위치는 `%LOCALAPPDATA%\Cloudroom`(이미 설치되어 있으면 그 위치)이고, 관리자 권한은 필요 없습니다. 시작 메뉴 바로 가기와 제어판(설치된 앱) 항목도 만듭니다.
- 설치 폴더의 `uninstall.exe`는 같은 프로그램을 제거 모드로 쓰는 것입니다. 제어판에서 제거하면 같은 스타일의 창이 나오고, **설정 파일 삭제**를 체크하면 설정과 로그까지 지웁니다. 체크하지 않아도 `%LOCALAPPDATA%\com.cloudroom.desktop`(웹뷰 저장소, 채팅 기록)과 업데이트 임시 파일은 항상 지웁니다. 화면 없이 제거하려면 `uninstall.exe /silent`(설정 파일까지 지우려면 `/deletesettings` 추가)를 씁니다.
- 앱의 자동 업데이트는 내려받은 설치 프로그램을 `/P /UPDATE /R`로 실행합니다. 이 모드에서는 질문 없이 진행 막대만 보여 주고, 실행 중인 앱이 끝나기를 기다린 뒤(최대 15초, 그래도 남으면 설치 폴더의 앱만 종료) 파일을 교체하고 앱을 다시 실행합니다. 교체 중 실패하면 이전 파일로 되돌리고 오류를 표시합니다. 진행 기록은 `%LOCALAPPDATA%\Cloudroom\logs\installer.log`에 남습니다.
- 시험용 옵션: `/D=<절대 경로>`(설치 위치 지정), `/NOSYSTEM`(제어판 항목과 바로 가기를 만들거나 지우지 않음), `/keep`(끝난 뒤 설치 프로그램 파일을 지우지 않음).
- 예전 NSIS 설치 프로그램으로 설치한 PC에도 덮어서 설치됩니다. 제어판 항목과 `uninstall.exe`는 새 것으로 바뀝니다.

## 소리 설정

- 소리 > 장치: 키보드, 마우스, 타블렛마다 음량과 소리 팩을 고릅니다. 내가 고른 팩은 서버를 통해 같은 세션 사람들에게 전해지고, 상대의 소리는 그 사람이 고른 팩으로 들립니다. "타인의 소리를 내가 선택한 소리로 듣기"를 켜면 상대의 선택을 무시하고 내 팩으로 들립니다.
- 소리 > 효과: 가상 서라운드가 켜져 있으면 세션 사람들이 가상 사무실의 4x4 자리에 무작위로 앉고(청취자는 가운데), 소리가 좌우 위치와 거리에 따라 달라지며 약한 잔향이 붙습니다. 채널 밸런스는 좌우로 얼마나 쏠리게 할지를 정하고 맨 왼쪽은 쏠림 없음(사용 안 함), 맨 오른쪽은 90:10입니다.
- 출력 장치 선택은 앱 내장 오디오 엔진을 사용하며, 내장 엔진을 쓸 수 없을 때만 WebView 오디오로 재생합니다.
- 서버는 한 사람이 보내는 입력 이벤트를 초당 10개로 제한합니다. 세션 최대 인원 기본값은 16명입니다.
- 전역 키보드·마우스 감지는 클라이언트에서 처리합니다.

## 소리 팩

`client/resources/sounds` 아래에 장치별 폴더(`Device_Keyboard`, `Device_Mouse`, `Device_Pen`)를 두고, 그 안에 팩 폴더를 만듭니다. 팩 폴더에는 표시 이름을 담은 `pack.json`이 있어야 목록에 나타납니다.

```
sounds/Device_Keyboard/01_Plastic/pack.json        {"name": {"ko": "플라스틱", "en": "Plastic"}}
sounds/Device_Keyboard/01_Plastic/plastic_alpha_R1.wav
sounds/Device_Keyboard/02_Thocky/thocky_mod_shift_hold.wav
sounds/Device_Mouse/01_Plastic/plastic_left_1.wav
sounds/Device_Mouse/02_Rubber/rubber_left_1.wav
sounds/Device_Pen/01_Paper/paper_pen_tap_1.wav
```

- 폴더 이름 앞의 숫자(`01_`)는 목록 순서이고, 팩 이름(`plastic`)은 폴더 이름에서 숫자를 뺀 값입니다.
- 파일 이름은 `(팩이름)_(종류)_(숫자).wav`이며 숫자는 생략할 수 있습니다. 같은 종류의 번호 변형은 무작위로 재생합니다.
- 키보드 종류: `alpha_R1`~`alpha_R4`, `mod_space`, `mod_backspace`, `mod_tab`, `mod_enter`, `mod_caps`, `mod_esc`(또는 `escape`), `mod_shift`, `mod_ctrl`, `mod_alt`. 마우스 종류: `left`, `middle`, `right`, `wheel`, `side_back`, `side_forward`. 펜 종류: `pen_tap`, `pen_stroke`.
- hold: Shift, Ctrl, Alt와 마우스 left, middle, right는 누를 때 `_hold`, 뗄 때 `_release` 파일을 씁니다(예: `thocky_mod_shift_hold`, `thocky_mod_shift_release`). `_hold`만 있는 옛 이름은 `_hold_down`으로 읽고, hold 파일이 없으면 일반 소리를 누를 때 한 번만 냅니다.
- 형식은 PCM WAV(8·16·24·32비트, 샘플레이트 무관)이며, 모노는 모노로, 2채널 이상은 앞의 2채널만 스테레오로 읽습니다. 재생할 때 출력 장치의 샘플레이트에 맞춰 보간합니다.
- 기본 팩들은 16비트 44100Hz WAV로 만들었습니다
- 새 파일 이름은 `tools/make_sounds.py`로 Prototype 소리를 만들 때도 같은 규칙을 따릅니다. 이미 있는 파일은 덮어쓰지 않습니다.

## 버저닝
- 서버: /server/Cargo.toml 에서 version 수정
- 클라이언트: /client/src-tauri/Cargo.toml 에서 version 수정

## 업데이트
- 서버의 데이터 폴더(`CLOUDROOM_DATA`)에서 파일 교체
  - Windows: `client-version.json`, `downloads/Cloudroom64Setup.exe`
  - macOS: `client-version-mac.json`, `downloads/Cloudroom.app.tar.gz`(자동 업데이트), `downloads/Cloudroom.dmg`(새로 설치용, `/download-mac`으로 받을 수 있음. `client-version-mac.json`의 `dmg` 항목이 가리킴)
- macOS 자동 업데이트는 실행 중인 `Cloudroom.app`을 새 앱으로 바꾸고 다시 실행합니다. 앱 폴더에 쓸 권한이 없으면 관리자 암호를 묻고, dmg 안에서 실행 중이면 응용 프로그램 폴더로 옮기라고 안내합니다. 0.1.4 이하 macOS 클라이언트는 이 기능이 없어 한 번은 dmg로 직접 설치해야 합니다.
- ad-hoc 서명이라 업데이트 후 입력 모니터링 권한이 풀릴 수 있습니다. 앱을 켜거나 구름에 참가할 때 권한이 없으면 안내 팝업이 뜨고, "허용"을 눌러 macOS 프롬프트 또는 시스템 설정에서 Cloudroom을 켜면 됩니다.

### 패치노트

`client/changelog.yaml`의 `changelog` 목록은 최신 버전부터 작성합니다. 제목 필드는 `tagline`, `date`, `version` 순으로 쓰며 각 필드는 생략할 수 있습니다. 화면에서도 이 순서로 표시하고, 생략한 필드의 공간은 남기지 않습니다.

```yaml
changelog:
  - tagline: "<패치 요약>"
    date: "<날짜"
    version: "v<버전>"
    showAfterLaunch: true
    versions:
      - number: "<변경 사항 제목>"
        items:
          - "변경 내용을 작성합니다. 긴 문장은 자동으로 줄바꿈됩니다."
```

업데이트 후 실행 시에는 실행 중인 앱 버전과 일치하고 `showAfterLaunch: true`인 항목만 표시합니다. 자동 표시할 항목에는 `version`을 작성해야 합니다. 설정의 버전 버튼은 전체 기록을 탐색하며, 현재 읽는 버전과 앞뒤 최대 3개씩만 화면 요소로 렌더링합니다.

프런트엔드 회귀 검사는 레포 루트에서 `node --test client/tests/changelog.test.js`로 실행합니다. `client`에서 개발 서버를 실행한 뒤 `/tests/changelog-ui.html`의 **자동 검증** 버튼으로 24개 버전 왕복 스크롤, 제목 고정·밀림, 그라데이션, 줄바꿈을 확인할 수 있습니다. 이 검증 페이지는 배포 빌드에 포함되지 않습니다.

게스트 자리 복귀의 구현 동작과 검증 방법은 [문서](docs/guest-seat-recovery.md)에 정리했습니다.

## TODO
- 키보드(플라스틱) 사운드 파일 잡음 제거 재작업
- 타블렛 인식 고치기
- alt+tab 조합 입력 시 tab 소리가 나지않는 현상 고치기(저수준 키보드 훅 추가하지 않으면 어려운 것으로 보임)
- macOS 채팅 알림을 Discord처럼 표시하기: 보낸 사람의 아바타를 크게, 앱 아이콘을 우측 하단에 표시. 커뮤니케이션 알림(`INSendMessageIntent` + `UNUserNotificationCenter`)이 필요하며, Apple Developer 서명과 Communication Notifications entitlement, macOS 12 이상이 필요함. 현재는 `notify-rust`로 왼쪽에 앱 아이콘, 오른쪽에 아바타를 표시함

## TODO???
- 서버??
- 친구 목록??
- WebView 사용하지 않고 그래픽 요소를 최대한 줄인 클라이언트??
- macOS/Linux 클라이언트??

## LICENSE
- 이모지: [Twemoji](https://github.com/jdecked/twemoji) © Twitter, Inc. [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 라이선스, [Noto Emoji](https://github.com/googlefonts/noto-emoji) © Google Inc. [SIL OFL 1.1](https://openfontlicense.org/open-font-license-official-text/) 라이선스
  `client/assets/emoji_profile`, `client/assets/emoji_system`에 포함되어 있으며 사용자의 프로필 아이콘으로 사용됨.
