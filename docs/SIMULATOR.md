# 시뮬레이터 (설계, 2026-11-30)

장치를 흉내 내는 기능입니다. 받은 패킷이 정해 둔 패턴과 맞으면 사용자가 정한 값을 보냅니다. 동작 목록에는 반복과 Sleep 을 넣을 수 있습니다.
대상은 지금 열린 탭입니다(시리얼, TCP 클라이언트, SSH, Telnet). 예를 들어 PC 시리얼 포트를 장치 쪽에 연결해 장치 역할을 시킬 수 있습니다.

## 1. 소유자 결정 (2026-11-30)

- 형태: **규칙 표**(코딩 없이)와 **스크립트 API `sim`** 을 둘 다 둔다. 표는 스크립트로 내보낼 수 있다.
- 연결: 기존 연결 탭만 쓴다. TCP 서버 대기 모드는 1차 범위 밖이다.
- 보낼 값에 넣을 수 있는 것:
  - 고정 값
  - 반복 번호
  - 받은 패킷의 바이트

  체크섬 같은 계산은 스크립트로 한다.

## 2. 실행 구조

- 규칙 집합(JSON)을 JavaScript 소스로 만든 뒤, **기존 스크립트 엔진으로 실행**한다. 새 엔진은 만들지 않는다.
  - 스레드, Stop, 출력 패널, 오류 줄 번호는 스크립트와 같다.
- 백엔드에는 파일 대신 소스 문자열을 받는 실행 명령(`script_run_source`: 이름, 소스, 기준 폴더, 탭)을 더한다.
  - 지금의 `script_run` 은 파일 경로만 받는다.
  - 이름(예: `Simulator: modem.twsim`)은 출력 패널과 오류 위치 표시에 쓰인다.
- 시뮬레이터는 화면에서 탭마다 하나다. 스크립트에서는 `sim` 을 여러 개 만들어도 된다.
- **Export as script…** 는 같은 생성 코드를 `.js` 로 저장한다.
  - 맨 위에 `/// <reference path="termworker.d.ts" />` 를 넣는다.
  - 사람이 읽고 고쳐 쓸 수 있게 생성한다: 들여쓰기, 규칙마다 주석.

## 3. 받기와 맞추기

- **기준 데이터**: 받은 원래 바이트(`s.bytes` 와 같은 흐름, 문자 변환 전)를 쓴다. 텍스트 대기 버퍼와는 별개다.
- **트리거 종류**:

  | 종류 | 입력 | 바이트로 |
  |---|---|---|
  | Text | 문자열. 이스케이프 `\r \n \t \0 \xNN \\` | UTF-8 (1차는 탭 인코딩과 무관, 문서에 적음) |
  | Char | 글자 하나, 또는 제어 문자 이름(NUL SOH STX ETX EOT ENQ ACK BEL BS TAB LF CR DLE DC1/XON DC3/XOFF NAK SYN ETB CAN ESC DEL) | 1바이트(또는 UTF-8 글자) |
  | Hex bytes | `AA 55 ?? 01` (공백·쉼표는 선택, `??` 는 아무 바이트 한 개) | 패턴 |
  | Hex byte | `05`, `0x05` | 1바이트 |
  | On start | 없음 | 시뮬레이터가 시작할 때 한 번 (주기 송신 등) |

- **맞추는 법 (끝 맞춤)**
  - 바이트가 하나 들어올 때마다 버퍼 끝이 패턴과 같은지 본다.
  - 같은 바이트에서 여러 규칙이 맞으면 **표에서 위에 있는 규칙 하나만** 실행한다. 그래서 긴 패턴을 위에 두라고 문서에 적는다.
  - 맞으면 버퍼를 비운다. 맞은 바이트는 다시 쓰지 않으므로 겹친 패턴이 두 번 실행되지 않는다.
  - 버퍼는 가장 긴 패턴 길이만큼만 남긴다.
- **rx**: 맞은 바이트를 말한다. 길이는 패턴과 같고, `??` 자리에는 실제로 받은 값이 들어간다.

## 4. 동작

동작 목록은 위에서부터 차례로 실행한다. 반복은 안에 목록을 가지며, 겹쳐 쓸 수 있다.

| 동작 | 내용 |
|---|---|
| Send text | 문자열(이스케이프와 자리표시자) |
| Send hex | `01 {i} {rx[2]}` |
| Sleep | ms (0–86,400,000) |
| Repeat N times | 안의 목록을 N번 (1–1,000,000). 반복 번호는 0부터 |
| Repeat until | 조건은 둘 중 하나: `received <패턴>`(트리거와 같은 네 종류) 또는 `stopped`(Stop 할 때까지). 최대 횟수는 선택 |
| Wait for | `<패턴>`, timeout ms. 맞으면 `{rx}` 가 그 바이트로 바뀐다. 시간이 지나면 이 규칙의 이번 실행을 끝내고 로그를 남긴다 |
| Log | 출력 패널에 문구 |
| Stop simulator | 시뮬레이터를 끝낸다 |

- **Repeat until 의 조건 검사**
  - 반복을 시작하기 전에 검사한다.
  - "received" 는 그 반복이 시작된 뒤 받은 것만 센다(래치).
  - 안의 Sleep 은 끊지 않는다. 그래서 최대 한 번의 반복만큼 늦게 멈출 수 있다.
  - 이 조건 검사가 규칙의 트리거를 막지는 않는다. 같은 패턴의 규칙이 있으면 그 규칙도 실행된다.
- **반복 안에서 양보하기**: 생성 코드는 반복마다 이벤트 루프에 한 번 양보한다(`await` 한 번). Sleep 없는 반복이 다른 규칙과 Stop 을 막지 않게 하려는 것이다.
- **자리표시자**: `{{` 를 쓰면 `{` 글자 하나가 된다.
  - `{i}` `{j}` `{k}`: 바깥 반복부터 순서대로 붙는 반복 번호다. `{i+1}`, `{i-1}` 처럼 정수를 더하거나 뺄 수 있다.
    - Send hex 에서는 1바이트(값 & 0xFF)가 된다.
    - Send text 에서는 10진수 숫자 글자가 된다.
  - `{rx}`, `{rx[n]}`, `{rx[a:b]}`: 맞은 바이트 전부, n번째 바이트, 구간이다. n 은 0부터 세고, 음수는 끝에서 센다. 구간은 Python 과 같다.
    - Send hex 와 Send text 모두 원래 바이트 그대로 넣는다.
- **다시 맞을 때**: 규칙이 실행 중인데 그 규칙이 다시 맞으면, 규칙마다 정한 대로 한다. **Ignore**(기본)는 무시하고, **Queue** 는 끝난 뒤 실행한다.
- **동시 실행**: 서로 다른 규칙은 함께 돈다. 엔진은 한 스레드에서 협력식으로 돈다. On start 규칙의 무한 반복도 Sleep 이나 양보 중에는 다른 규칙의 응답을 막지 않는다.

## 5. 화면 (UI 문구는 영어)

- 상태 표시줄에 **Simulator** 버튼을 둔다. 탭이 있을 때만 보인다.
  - 누르면 터미널 아래에 Simulator 패널이 열린다(HDLC·TFTP 패널과 같은 방식).
  - 시뮬레이터가 실행 중이면 버튼이 켜진 상태로 보인다.
- **도구 줄**: Start, Stop, New, Open…(최근 8개), Save, Save as…, Export as script…, Log matches(체크).
- **규칙 표**: 열은 사용 체크, #, When received(종류와 값), Do(동작 한 줄 요약), If running(Ignore/Queue), Hits 다.
  - 행을 고르면 아래에 동작 목록 편집기가 열린다.
  - 편집기에서는 동작을 추가·삭제·위아래 이동하고, 반복 안팎으로 옮길 수 있다.
  - 규칙 행도 위아래로 옮길 수 있다(순서가 우선순위다).
- **입력 검증**: 아래 경우 그 칸을 빨갛게 표시하고 Start 를 막는다.
  - 잘못된 hex 와 자리표시자, 빈 패턴
  - 범위를 벗어난 숫자
  - 반복 바깥에서 쓴 `{i}`
- **실행 중 편집**: 편집은 할 수 있지만 다시 시작해야 반영된다. 이때 "Restart to apply" 표시를 띄운다.
- **로그**: 기존 스크립트 출력 패널에 `HH:MM:SS.mmm #2 RX AA 55 01 01` 와 보낸 바이트 `TX 01 00` 을 남긴다. Log matches 가 켜져 있을 때만 남긴다.
- **Hits**: 규칙마다 맞은 횟수다. 실행할 때마다 0부터 센다.
- **파일**: `.twsim` 이다.
  - 형식은 JSON `{ "version": 1, "rules": [...] }` 이고, 사람이 읽을 수 있게 들여쓴다.
  - 저장하지 않고 패널을 닫거나 다른 파일을 열면 묻는다.

## 6. 스크립트 API

```js
/// <reference path="termworker.d.ts" />
const sim = tab.simulator({ log: true });
sim.on("AT\r", () => tab.send("OK\r\n"));
sim.on(sim.hex("AA 55 ?? 01"), async (m) => {
  for (let i = 0; i < 10; i++) {
    tab.sendBytes([0x01, i, m.bytes[2]]);
    await sleep(100);
  }
}, { ifRunning: "ignore" });
sim.on(0x05, () => tab.sendBytes([0x06]));
await sim.run();          // Stop 이나 sim.stop() 까지
```

- **패턴**: 문자열(UTF-8), 숫자(1바이트), 배열 또는 `Uint8Array`, `sim.hex("AA ?? 01")` 를 받는다.
- **m**: `{ bytes: Uint8Array, rule: 번호 }` 이다.
- **그 밖**: `sim.stats()` 는 규칙별 맞은 횟수, `sim.stop()` 은 시뮬레이터를 멈춘다. 보낼 때 쓰는 `fromHex("01 02")` 는 없으면 더한다(지금 있는 `hex(bytes)` 와는 반대 방향).
- `termworker.d.ts` 와 [SCRIPTING.md](SCRIPTING.md) 를 함께 고친다. 예제 `examples/scripts/simulator.js` 를 둔다.

## 7. 시험

- `cargo test`: 기존 가짜 장치 시험 틀에서 아래를 확인한다.
  - 끝 맞춤, `??`, 표 순서, 소비
  - 자리표시자 (`{i±n}`, `{rx[n]}`, 음수, 구간)
  - Repeat N, Repeat until (래치·최대 횟수), Wait for 시간 초과
  - Ignore/Queue, 양보(Sleep 없는 반복 중에도 다른 규칙이 응답함), Stop
  - 생성 코드가 그대로 실행되는지
- 화면: `npm run build`. 이어서 Ubuntu Xvfb 에서 socat 가상 시리얼 쌍을 쓴다.
  - 앱이 한쪽 포트를 연다.
  - 반대쪽에서 패킷을 보내고 응답을 확인한다.
  - 스크린샷을 찍는다(`scripts/dev/x11.py`).
- Windows 화면 확인은 소유자 Windows PC 에서 한다.

## 8. 1차 범위 밖

- TCP 서버 대기 모드
- 표에서 체크섬 계산 (합, XOR, CRC16)
- 정규식 트리거
- 아무 데이터나 시간 간격으로 패킷을 나누는 트리거
- 변수 저장과 조건 분기(if)
- 탭 인코딩(EUC-KR 등)에 맞춘 텍스트 패턴
- 세션 프로필에 시뮬레이터 파일을 붙여 자동 시작하기

## 9. 구현된 모양 (2026-11-30)

설계대로 구현했습니다. 아래는 코드의 위치와, 설계에 없던 것·설계와 다르게 정한 것입니다.

### 코드

| 부분 | 파일 |
|---|---|
| 실행 명령 `script_run_source`, 공용 시작 경로 `start()`, UI 알림 `__tw.notify` | [src-tauri/src/script/mod.rs](../src-tauri/src/script/mod.rs) |
| 엔진 쪽 API `tab.simulator()`, `fromHex()` | [src-tauri/src/script/prelude.js](../src-tauri/src/script/prelude.js) |
| `.twsim` 읽기·쓰기 명령(`.twsim`만, 쓰기는 `.js`도) | [src-tauri/src/commands.rs](../src-tauri/src/commands.rs) `sim_file_read`, `sim_file_write` |
| 파일 형식, 검증, JS 생성 (가져오는 것 없음) | [src/lib/simulator.ts](../src/lib/simulator.ts) |
| 탭마다의 상태, 파일, 실행 | [src/lib/simstore.ts](../src/lib/simstore.ts) |
| 패널과 상태 표시줄 버튼 | [src/components/SimulatorPanel.tsx](../src/components/SimulatorPanel.tsx) |
| 시험 | [src-tauri/src/script/sim_tests.rs](../src-tauri/src/script/sim_tests.rs), 픽스처 [sim_fixtures/](../src-tauri/src/script/sim_fixtures/), 생성기 시험 [scripts/dev/simgen-test.mts](../scripts/dev/simgen-test.mts) |

- 맞은 횟수는 `script:notify` 이벤트(답을 기다리지 않음)로 150 ms마다 UI에 갑니다. `script:request`는 답을 기다리므로 쓰지 않았습니다.
- 생성기 시험: `node scripts/dev/simgen-test.mts` (Node 22.18 이상은 TypeScript를 바로 실행합니다. 새 npm 의존성 없음). `sim_fixtures/*.twsim`에서 만든 `*.js`가 커밋된 것과 같은지 보고, `--write`면 다시 씁니다. `cargo test`는 그 `*.js`를 가짜 호스트에 대고 실행합니다.

### 파일 형식 (`.twsim`, version 1)

```json
{
  "version": 1,
  "log": true,
  "rules": [
    {
      "enabled": true,
      "trigger": { "kind": "text", "value": "AT\\r" },
      "ifRunning": "ignore",
      "actions": [
        { "type": "sendText", "text": "OK\\r\\n" },
        { "type": "repeat", "count": 3, "actions": [{ "type": "sendHex", "hex": "01 {i} {rx[2]}" }, { "type": "sleep", "ms": 50 }] },
        { "type": "repeatUntil", "until": "received", "pattern": { "kind": "hex", "value": "?? 0D" }, "max": null, "actions": [] },
        { "type": "waitFor", "pattern": { "kind": "char", "value": "ACK" }, "timeoutMs": 1000 },
        { "type": "log", "text": "got {rx}" },
        { "type": "stop" }
      ]
    }
  ]
}
```

- `trigger.kind`: `text`, `char`, `hex`(Hex bytes), `byte`(Hex byte), `start`(On start).
- **`log`(Log matches 체크)를 파일에 넣었습니다.** 설계의 `{ version, rules }`에 한 칸 더한 것입니다. 규칙 집합마다 다르게 쓰는 설정이라서입니다.

### 설계에 없던 것, 다르게 정한 것

- **패널 닫기(X)는 숨기기입니다.** 규칙과 실행은 그대로 남고, 실행 중이면 상태 표시줄 버튼이 켜져 있습니다. 그래서 "저장 안 한 변경" 질문은 패널을 닫을 때가 아니라 **New, Open…(최근 파일 포함), 탭을 손으로 닫을 때**(탭의 ×, Ctrl+Shift+W), **창을 닫을 때**(저장 안 한 탭마다 한 번, 취소하면 창이 남음) 합니다. 스크립트가 `close()`로 닫는 탭은 묻지 않습니다.
- **Wait for와 Repeat until의 "received"는 바이트를 쓰지 않습니다.** 규칙의 맞추기와 따로 보며, 같은 바이트에 맞는 규칙이 있으면 그 규칙도 실행됩니다(설계 4절의 Repeat until과 같은 방식을 Wait for에도 적용).
- Wait for의 timeout `0`은 "시간 제한 없음"입니다(범위 0–86,400,000).
- **Hits는 무시(Ignore)·대기(Queue)된 것까지 맞은 횟수 전부**입니다. 로그에는 `(ignored: rule still running)`, `(queued: …)`가 붙습니다.
- 텍스트의 `\xNN`은 **바이트 NN**입니다(0x80 이상도 UTF-8로 바꾸지 않음). 다른 글자는 UTF-8입니다.
- Send text도 **그대로의 바이트**를 보냅니다(탭의 Enter 설정 CR/LF로 바꾸지 않음).
- Log 동작에도 자리표시자를 쓸 수 있습니다. 숫자는 10진수, `{rx…}`는 16진수로 나옵니다. Log 동작의 줄은 Log matches와 상관없이 항상 나옵니다.
- TX 로그: 규칙 안의 보내기(`m.send`)는 `#n TX`로, 스크립트가 `tab.send…`로 보낸 것은 번호 없이 `TX`로 남깁니다. `tab.send(text)`는 Enter 변환 전의 UTF-8로 적습니다.
- 반복은 3단까지 겹칠 수 있습니다(`{i}` `{j}` `{k}`). 더 깊으면 그 반복에 오류를 표시합니다.
- `{rx[n]}` 범위 검사는 길이를 알 수 있을 때 미리 합니다(트리거 길이, Wait for 뒤에는 그 패턴 길이, 반복 안의 Wait for로 길이가 바뀌면 "모름"). 모르는 곳은 실행 중에 범위를 벗어나면 그 규칙 실행만 오류로 끝납니다. On start 규칙에서 Wait for 전의 `{rx}`는 오류입니다.
- 트리거가 잘못되면 그 칸 하나만 오류로 보입니다(동작의 `{rx}`에 덧붙여 오류를 내지 않음).
- 사용하지 않는(체크 끈) 규칙은 오류가 있어도 Start를 막지 않고, 생성 코드에는 주석 한 줄로만 남습니다. 뒤 규칙 번호가 표와 같게 `{ rule: n }`을 붙입니다.
- Start는 탭이 연결되어 있고 사용하는 규칙이 하나 이상일 때만 됩니다. Start하면 스크립트 출력 패널이 열립니다(스크립트 실행과 같음).
- 저장하지 않은 규칙 집합의 기준 폴더는 홈 폴더입니다.
- 엔진 API는 설계 6절에 더해: `sim.onStart`, `sim.sleep`(멈추면 규칙을 끝냄), `sim.yield`, `sim.waitFor`, `sim.latch`, `sim.cat`, `sim.at`, `sim.running`, `m.send`, `m.log`, `{ rule: n }`. 표에서 만든 코드가 이것들을 씁니다. [SCRIPTING.md](SCRIPTING.md) 5절.
- 생성 코드는 실행할 때와 내보낼 때 같습니다. 맨 위에 `/// <reference path="termworker.d.ts" />`와 `if (!tab) throw …` 한 줄이 있습니다.
- 패널 높이: 위쪽 경계를 끌어 바꾸고, 두 번 누르면 기본(350 px)으로 돌아갑니다. 최소 150 px(도구 줄과 규칙 2행), 최대는 터미널이 약 6줄(112 px) 남을 때까지입니다. 높이는 localStorage에 기억합니다. 스크립트 출력 패널도 같은 방식입니다(기본 190, 최소 80). 창이 작아지면 터미널 6줄을 남기고 패널이 줄어듭니다. 끄는 동안 터미널 크기 알림(SSH·Telnet)은 100 ms에 한 번까지만 보내고, 마지막 크기는 꼭 보냅니다([PanelResizer.tsx](../src/components/PanelResizer.tsx), `TermSession.tellSize`).
- "Start를 막는 문제"는 따로 한 줄을 쓰지 않고 머리줄의 빨간 표시(`2 problems: #1 …`, 툴팁에 목록, 누르면 그 규칙으로)로 보여 줍니다. 문제가 생기고 사라져도 표와 편집기가 밀리지 않습니다.
