# PopupBlocker (Rust)

런타임 의존성 없이 단일 네이티브 `.exe`(약 1.3 MB, 메모리 3~5 MB)로 동작하는 **범용 Windows 팝업 차단기 (카카오톡 전용 프리셋 내장)**입니다.

![PopupBlocker Dashboard](assets/dashboard.png)

## 주요 기능

- **초경량 순수 Rust + Win32 구현**: `windows-sys`, `serde`, `regex`(유한 오토마타 기반 ReDoS 면역)만 사용하여 무거운 런타임이나 GPU 프레임워크 없이 빠르게 동작합니다.
- **카카오톡 전용 프리셋 (3단계 개별 토글)**:
  - **독립 광고 팝업 차단**: `KakaoTalk.exe`의 광고 팝업 창을 감지해 즉시 숨김(`ShowWindowAsync(SW_HIDE)`). 메인 창, 대화방(`RICHEDIT50W`), 잠금모드(`LockModeView`), 컨텍스트 메뉴(`EVA_Menu`), 프로필·통화·이미지 뷰어 등은 보호합니다.
  - **하단 배너 광고 제거**: 메인 창 하단의 광고 배너를 숨기고 메인 뷰 높이를 자동 확장합니다(`LockModeView` 가드 및 2px 멱등성 가드 포함).
  - **메시지 알림 팝업 차단 (선택)**: 카카오톡 자체 우측 하단 메시지 알림 팝업을 선택적으로 숨길 수 있습니다.
- **범용 규칙 엔진 (`%AppData%\PopupBlocker\config.json`)**:
  - 어떤 Windows 프로그램이든 프로세스명, 창 클래스/제목 정규식, 96 DPI 정규화 크기, 확장 스타일(`WS_EX_*`) 조건으로 차단(`Hide` / `Close` / `MoveOffscreen`)하거나 예외(`Allow`)를 등록할 수 있습니다.
  - 평가 우선순위: `OS 핵심 프로세스 보호 → Allow 예외 → 사용자 규칙(priority 순) → 내장 프리셋`.
- **네이티브 Win32 대시보드 GUI & 시스템 트레이**:
  - Per-Monitor DPI V2(`WM_DPICHANGED`) 및 한글 폰트 대응, 32bpp 커스텀 방패 아이콘.
  - `X` 또는 `Esc`로 닫으면 트레이로 숨겨지며, 트레이 좌클릭 또는 프로그램 재실행 시 기존 대시보드 창을 앞으로 띄웁니다.
  - **안전한 복구**: 숨긴 창을 `(HWND, PID, ClassName)` 3중 검증 후 즉시 복구(방금 숨긴 창 / 모두 복구)할 수 있습니다.
- **창 구조 진단 도구 (`--dump-windows`)**:
  - 업데이트로 창 클래스명이 바뀌거나 새 앱 규칙을 만들 때 `popup-blocker.exe --dump-windows KakaoTalk` 또는 대시보드의 **창 덤프** 버튼으로 창 계층을 즉시 확인할 수 있습니다.

## 아키텍처 (SOLID & 최적화)

```text
src/
├── main.rs                 # Per-Monitor DPI V2, CLI(--dump-windows, --minimized), Mutex
├── error.rs                # AppError 도메인 에러 타입
├── app/controller.rs       # AppController::dispatch -> Vec<CommandEffect> (트레이/GUI SSOT)
├── config/                 # ConfigStore(config.json 손상 보호) + StartupRegistrar(HKCU\Run)
├── engine/                 # RuleEngine (사전 캐시 0-alloc 타겟 필터링 + 결정적 우선순위)
├── presets/                # CustomWindowHandler / LayoutPreset OCP 트레이트 + KakaoTalkPreset
├── monitor/                # SetWinEventHook(RAII) + 지연 Inspector + 조건부 스윕 + 진단 덤프
├── tracker.rs              # HiddenWindowTracker (HWND 재사용 방지 검증 + log_revision)
├── ui/                     # 순수 Win32 대시보드 GUI, 32bpp 방패 아이콘(RAII), 트레이
└── win32/                  # Win32 래퍼, ProcessNameCache(0-alloc 참조 조회), ActionExecutor(DIP)
```

## 빌드 및 실행

### 요구 사항
- Windows 10 / 11 (x64)
- Rust (`stable-x86_64-pc-windows-gnu` 또는 `msvc`)

### 빌드
```powershell
# PowerShell (한글 경로에서도 안전하게 rust-lld로 빌드)
.\build.ps1
```
또는 일반 Cargo 환경:
```powershell
cargo test
cargo build --release
```

### 실행 옵션
```powershell
# 기본 실행 (대시보드 GUI 표시 + 트레이 상주)
.\target\release\popup-blocker.exe

# 트레이로 조용히 시작 (윈도우 자동 실행용)
.\target\release\popup-blocker.exe --minimized

# 실행 중인 창 구조 진단 덤프
.\target\release\popup-blocker.exe --dump-windows KakaoTalk
```

## 설정 예시 (`%AppData%\PopupBlocker\config.json`)

```json
{
  "schema_version": 1,
  "run_at_startup": false,
  "restore_user_hidden_on_exit": true,
  "dry_run": false,
  "presets": {
    "kakaotalk": {
      "block_ad_popup": true,
      "collapse_bottom_banner": true,
      "block_message_toast": false
    }
  },
  "custom_rules": [
    {
      "id": "example-rule",
      "name": "예시 업데이트 팝업",
      "enabled": false,
      "priority": 100,
      "process_name": "ExampleApp",
      "scope": "TopLevel",
      "class_name_pattern": "^PopupWnd.*",
      "title_pattern": "업데이트|광고",
      "min_width": null,
      "max_width": 600,
      "min_height": null,
      "max_height": 500,
      "required_ex_styles": [],
      "action": "Hide"
    }
  ]
}
```
