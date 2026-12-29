# SolveTypes — Матрица тактик и решений Solver

Этот документ описывает, какие тактики пробует **Solver (Решатель)** в ответ на обнаруженные симптомы из [`BlockTypes.md`](./BlockTypes.md), в каком порядке он их применяет и какие действия предлагает пользователю.

Тактики делятся на:
- **Автоприменяемые (`AutoApply`)** — оболочка может безопасно сохранить их в `conf.env`, `utils/youtube_ws.enabled`, `lists/list-general-user.txt`, `bin/ACTIVE_*.bin` или выполнить встроенный фикс (`discord::fix_openh264`).
- **Рекомендательные (`ManualAdvice`)** — затрагивают системный DNS, настройки браузера или требуют VPN/прокси; Solver *проверяет* гипотезу внутри своих проберов (не ломая ОС), доказывает, что она помогает, и выдаёт понятную инструкцию под текущую ОС.

---

## Общий пайплайн решения

```text
1. Baseline-диагностика (без zapret)
   ├── DNS-проба: системный DNS vs DoH (Cloudflare / Google / Quad9)
   ├── TCP SYN проба (IPv4 / IPv6, системный IP и DoH-IP)
   ├── TLS 1.2 / TLS 1.3 проба с проверкой сертификата (детекция MITM)
   ├── HTTP-проба (детекция заглушек / Host-блока)
   ├── Потоковая проба 64 КБ (детекция 16KB freeze на медиа-доменах)
   └── Профильные пробы (QUIC Initial, UDP STUN для Discord Voice, OpenH264 на Linux)
        │
        ▼
2. Планирование тактик (planner.rs) по дереву решений
   ├── Ранний выход при 100% NotBlocked (обход не нужен)
   ├── Ранний выход при чистом B1 IpBlackhole на всех DoH-IP (zapret не поможет)
   ├── Проверка D1: отсутствие пользовательских доменов в hostlist
   └── Формирование упорядоченной очереди тактик под найденные симптомы
        │
        ▼
3. Выполнение тактик (runner.rs) с временным применением и откатом
   ├── Изоляция DNS: если A1–A3, пробы идут на DoH-IP с оригинальным SNI/Host
   ├── Временная подстановка list-general-user.txt при D1 (с восстановлением)
   ├── Тест классов стратегий (представители split / multisplit / disorder / fake / alt)
   ├── Профильные тактики (YoutubeWsMode, gamefilter_udp/tcp, UDP-фейки)
   └── Тюнинг TTL (3..20) на лучшей стратегии, если авто-TTL не пробил
        │
        ▼
4. Вердикт (SolverReport)
   ├── Диагноз по каждому домену/сервису
   ├── Проверенная рабочая конфигурация (что именно помогло)
   └── Кнопка «Применить» (AutoApply) + текстовые советы (ManualAdvice)
```

---

## Матрица «Симптом → Тактики → Решение»

| Код | Симптом | Тактики, которые пробует Solver | Результат / Действие (`ActionableFix`) |
|---|---|---|---|
| **A1** | `DnsPoisoning` | 1. Повторная проверка целевых доменов напрямую по чистым IP из DoH (с сохранением SNI/Host).<br>2. **DNS Auto-Solver**: бенчмарк пула DoH-серверов (`Cloudflare 1.1.1.1`, `Google 8.8.8.8`, `Quad9 9.9.9.9`, `AdGuard 94.140.14.14`, `Mullvad 194.242.2.2`) на затронутом домене для выбора самого быстрого незаблокированного апстрима.<br>3. Если поверх DoH-IP проявился DPI (C1–C5) — дальнейший подбор стратегий ведётся с DoH-IP! | **AutoApply**: `EnableDnsProxy(best_upstream)` — включение встроенного прокси **ZapretDoH** в безопасном режиме **Split-DNS (`lists`)**: через DoH идут только домены из hostlist-списков, весь остальной DNS (локалка, корпоративный VPN, рунет) проходит в родной DNS через `SO_MARK = 0x40000000`. При сочетании с DPI — также **AutoApply** найденной стратегии.<br>**ManualAdvice**: только если ни один DoH-сервер не ответил. |
| **A2** | `DnsNxdomain` | Аналогично A1: проба через DoH-IP + бенчмарк пула DoH-серверов для **ZapretDoH**. | **AutoApply**: `EnableDnsProxy(best_upstream)`. |
| **A3** | `DnsHijackTimeout` | Аналогично A1: проба через DoH-IP + бенчмарк пула DoH-серверов для **ZapretDoH**. | **AutoApply**: `EnableDnsProxy(best_upstream)`. |
| **A4** | `Ipv6Trap` | Принудительная проба по IPv4-адресам домена. | **ManualAdvice**: Отключить IPv6 на интерфейсе/роутере или настроить фильтрацию IPv6 (по IPv4 трафик проходит). |
| **B1** | `IpBlackhole` | 1. Проверка **всех** альтернативных IP домена из DoH (вдруг забанен только один узел CDN).<br>2. Если ни один IP не отвечает на TCP `SYN` → **остановка** для этого домена (не тратить время на перебор стратегий). | **ManualAdvice**: Честное сообщение: обнаружена блокировка по IP/ASN — `zapret` её не обходит, нужен прокси/VPN или смена CDN/IP. |
| **B2** | `TcpPortBlock` | Проверка альтернативного порта (443 vs 80) и альтернативных IP из DoH; для игровых портов — `gamefilter_tcp`. | **AutoApply**: `SetGamefilter { tcp: true }` (если помогло), иначе **ManualAdvice** про блокировку порта провайдером/фаерволом. |
| **B3** | `UdpQuicDrop` | 1. Для **Discord Voice**: включение `gamefilter_udp = true` + перебор `active_discord_fake` (`.bin` из `bin/`) + проверка STUN/UDP.<br>2. Для **Games**: `gamefilter_udp = true` + перебор `active_gamefilter_fake`.<br>3. Для **Web/YouTube QUIC**: проверка, работает ли TCP/TLS 1.3. | **AutoApply**: `SetGamefilter { udp: true }` + `SetDiscordFake` / `SetGamefilterFake`.<br>**ManualAdvice** (для браузерного QUIC): если TCP работает стабильно, а QUIC мёртв — отключить QUIC (`chrome://flags/#enable-quic`) в браузере. |
| **C1** | `SniReset` | 1. Проверка D1 (наличие домена в hostlist).<br>2. Быстрый отбор представителей разных классов стратегий (multisplit, multidisorder, fake, general ALT-варианты).<br>3. Если базовые не пробили — прогон остальных стратегий.<br>4. Если близко, но рвёт — тюнинг `dpi_desync_ttl`. | **AutoApply**: `SetStrategy(name)` (+ `SetTtl(Some(n))` если понадобился фиксированный TTL, + `AddUserDomains` при D1). |
| **C2** | `SniDrop` | То же, что C1, с приоритетом на `disorder` / `multisplit` / `fake` + подбор TTL (пассивный DPI часто чувствителен к границе сплита и TTL фейков). | **AutoApply**: `SetStrategy(name)` + `SetTtl(...)`. |
| **C3** | `HttpHostBlock` | Проверка HTTPS (443) + подбор стратегии, десинхронизирующей HTTP/80. | **AutoApply**: `SetStrategy(name)` + **ManualAdvice**: использовать HTTPS-Only режим в браузере. |
| **C4** | `TlsMitm` | 1. Проверка, не вызван ли MITM подменой DNS (A1) → проба на DoH-IP.<br>2. Подбор стратегии DPI, чтобы не допустить инжект провайдерской заглушки, с обязательной **валидацией сертификата** на успехе. | **AutoApply**: `SetStrategy(name)` (+ **ManualAdvice** про DoH, если заглушка шла через DNS). |
| **C5** | `StreamFreeze16k` | 1. Для **YouTube** (`googlevideo.com`): перебор `YoutubeWsMode` (`WsDisorder`, `WsDisorder2`, `WsFake`, `Disabled`) с проверкой реального чтения ≥64 КБ тела.<br>2. Для прочих доменов: стратегии с `wssize` / `multisplit` / `fake` + проверка чтения ≥64 КБ. | **AutoApply**: `SetYoutubeWs(mode)` + `SetStrategy(name)`. |
| **C6** | `TlsVersionSkew` | Подбор стратегии, пробивающей обе версии (TLS 1.2 и TLS 1.3); приоритет TLS 1.3. | **AutoApply**: `SetStrategy(name)`. |
| **D1** | `DomainNotInLists` | Проверка `lists/list-general.txt` и `lists/list-general-user.txt` (с учётом родительских доменов). Временное добавление недостающих доменов в `list-general-user.txt` на время проверки. | **AutoApply**: `AddUserDomains(vec![...])` — добавление доменов в `list-general-user.txt`. |
| **D2** | `BadTtlOrFake` | Проход по диапазону `dpi_desync_ttl` (`3..=20`, начиная с наиболее частых хопов `4, 5, 6, 7, 8, 3, 9..20`) на лучшей кандидатной стратегии; для UDP — смена `.bin`-фейка. | **AutoApply**: `SetTtl(Some(ttl))` и/или `SetDiscordFake` / `SetGamefilterFake`. |
| **D3** | `ClientCodecMissing` | (Linux + Discord): проверка наличия `libopenh264` в профилях Discord и доступности `ciscobinary.openh264.org`. | **AutoApply**: `FixDiscordOpenh264` — запуск встроенного установщика [`discord::fix_openh264`](../discord.rs). |

---

## Правила безопасности при тестировании

1. **Никаких тихих правок ОС**: Solver никогда не изменяет системный `/etc/resolv.conf`, `systemd-resolved`, Windows NIC DNS или `/etc/hosts`. Обход DNS проверяется изолированно внутри пробера (подключение к DoH-IP с оригинальным SNI/Host).
2. **Полный откат после прогона**: `ipset-all.txt`, `dpi_desync_ttl`, `youtube_ws.enabled`, `list-general-user.txt` и `ACTIVE_*.bin` сохраняются до старта и гарантированно восстанавливаются (включая отмену по `Esc`/`Ctrl+C`).
3. **Явное применение**: найденные изменения применяются только после подтверждения пользователя (кнопка «Применить» в TUI или флаг `--solve-apply` в CLI).
