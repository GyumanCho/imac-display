# iDisplay — 2012~2015 iMac을 MacBook 확장 모니터로

개인용 Rust 프로젝트입니다. MacBook에 가상 디스플레이를 만들고, 그 화면을 하드웨어 H.264(선택 시 HEVC)로 인코딩해 유선 기가비트 LAN 또는 Thunderbolt 브리지로 iMac에 보냅니다. iMac의 키보드·마우스 입력은 MacBook으로 되돌려 보냅니다.

```
MacBook (idisplay-sender, macOS 13+)                 iMac (iDisplay Receiver.app, macOS 10.15+, x86_64)
CGVirtualDisplay ─► ScreenCaptureKit ─► VideoToolbox ─TCP─► AVSampleBufferDisplayLayer (HW 디코딩, 전체화면)
CGEvent 주입 ◄──────────────────────────────────────TCP─── NSEvent 키보드/마우스
```

## 구성

| 크레이트 | 역할 |
|---|---|
| `crates/common` | 프로토콜 메시지·인코딩, TCP 프레이밍, iMac 모델표, 해상도/코덱/타일 결정 (Linux에서도 테스트됨) |
| `crates/sender` | MacBook: 가상 디스플레이(비공개 API `CGVirtualDisplay`), 타일별 ScreenCaptureKit 캡처, VideoToolbox 저지연 인코딩, 입력 주입 |
| `crates/receiver` | iMac: 테두리 없는 전체화면 창, 타일별 `AVSampleBufferDisplayLayer`, 입력 전달, 화면 잠자기 방지 |

## 지원 iMac (자동 인식: `hw.model`)

| 모델 | 패널 | 스트림 |
|---|---|---|
| iMac13,1/13,3/14,1/14,3/14,4/16,1 (21.5") | 1920×1080 | H.264 1타일 |
| iMac13,2/14,2 (27" 2012–2013) | 2560×1440 | H.264 1타일 |
| iMac16,2 (21.5" 4K, 2015) | 4096×2304 Retina | H.264 1타일 (Level 5.2 한계와 정확히 일치) |
| iMac15,1 (27" 5K, 2014/2015) | 5120×2880 Retina | H.264 2타일 (2560×2880 ×2) |
| iMac17,1 (27" 5K, 2015 말) | 5120×2880 Retina | H.264 2타일, `--codec hevc` 시 HEVC |

2016년형 iMac은 출시되지 않았습니다. 2013년 이전 모델은 Catalina(10.15)가 마지막이라 수신기 최소 버전을 10.15로 맞췄습니다.

## 빌드 (MacBook에서)

```sh
# Rust 설치: https://rustup.rs
./scripts/build-mac.sh
# → dist/idisplay-sender            (MacBook용)
# → dist/iDisplay Receiver.app      (iMac에 복사)
```

## 연결과 실행

1. 연결 방법은 둘 중 하나입니다. 프로그램은 일반 TCP라 IP만 통하면 어느 쪽이든 동작합니다.
   - **유선 LAN (권장, 어댑터 구하기 쉬움):** iMac 뒷면 기가비트 LAN 포트 ↔ MacBook USB-C 기가비트 이더넷 어댑터를 랜선 하나로 직접 연결합니다. 공유기 없이도 양쪽에 169.254.x.x 주소가 자동으로 잡힙니다. 공유기에 같이 꽂아도 됩니다. 기본 비트레이트는 최대 200Mbps(5K 60Hz 기준, 두 조각 합계)라 1Gbps 안에 여유 있게 들어갑니다.
   - **Thunderbolt:** Apple Silicon MacBook ↔ 2012–2015 iMac은 Apple **Thunderbolt 3(USB-C)–Thunderbolt 2 어댑터** + Thunderbolt 케이블이 필요합니다. 양쪽 **시스템 설정 > 네트워크 > Thunderbolt 브리지**가 활성화되면 169.254.x.x 주소가 자동으로 잡힙니다.
2. iMac: `iDisplay Receiver.app`을 실행합니다. 처음 한 번은 `xattr -dr com.apple.quarantine "iDisplay Receiver.app"` 후 실행하세요. 화면에 iMac 주소가 표시됩니다.
3. MacBook: `./idisplay-sender 169.254.x.x`
   - 처음 실행 시 터미널에 **화면 기록**과 **손쉬운 사용** 권한을 허용해야 합니다 (시스템 설정 > 개인정보 보호 및 보안).
   - 옵션: `--fps 30|60`, `--codec auto|h264|hevc`, `--bitrate-mbps N`
4. MacBook 디스플레이 설정에 "iMac (모델명)" 디스플레이가 확장으로 추가됩니다. 배치는 시스템 설정 > 디스플레이에서 조정합니다.
5. 종료: MacBook에서 Ctrl+C, iMac에서 ⌃⌥⌘Q.

## 검증 상태

- Linux에서 `cargo test --workspace` 11개 통과 (프로토콜 왕복, TCP 루프백 핸드셰이크·프레임 전송, 전 모델 스트림 계획).
- `cargo clippy --target aarch64-apple-darwin` / `x86_64-apple-darwin` 경고 0으로 타입체크 통과 (macOS 프레임워크 바인딩 포함).
- **아직 실제 Mac에서 링크·실행하지 않았습니다.** 실기기에서 먼저 확인할 것:
  1. `CGVirtualDisplay` 생성과 HiDPI 모드 적용 (비공개 API)
  2. 2012–2013 iMac에서 1440p60 디코딩 부하
  3. 5K 두 타일 경계의 찢어짐 (타일은 독립적으로 표시됨)

## 알려진 제한 (v0.1)

- 오디오 전송, 자동 탐색(Bonjour), 자동 재연결, 미러링 모드는 아직 없습니다.
- 가상 디스플레이는 비공개 API라 macOS 업데이트로 깨질 수 있습니다 (개인용 전제).
