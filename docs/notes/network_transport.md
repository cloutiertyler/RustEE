# Empire Earth network transport: design notes from the decompilation

Scope: how the base game talks to other copies of itself on a LAN or by direct IP, precisely
enough to interoperate byte for byte. Three binaries take part:

- `TCP Protocol.dll` (`decomp/src/tcp-protocol/`): the sockets. Exports `NPIM*` functions that
  the engine calls through a plug-in table. Addresses below marked **tcp:**.
- `Low-Level Engine.dll` (`decomp/src/low-level-engine/`): `NEProtocol`, `NEMessage` and its
  subclasses, `NESynchronousServer`/`Client` (the lockstep host and client). Marked **lle:**.
- `Empire Earth.exe` `Communications\` code (`EEClient`, `EEHost`, `EEM*` messages). Marked
  **ee:**.

Both DLLs load at `0x10000000`, so bare addresses would collide; the prefix says which binary.
Constants in the DLL were confirmed against `binaries/TCP Protocol.dll` (`.rdata` floats, the
x87 instructions Ghidra folds away). Everything here is described in our own words.

Confidence tags: **[sure]** read directly, consistent across functions; **[likely]** one clear
reading; **[gap]** not in the code we can read, or not yet read.

Message encoding (the four-byte header, the engine and game type ids, the layouts of most game
commands) is already in `notes/recorded_games.md` section 5. This note adds what the network
does around it and the messages that note left out.

---

## 1. Sockets

| Socket | Kind | Port | Who | Evidence |
| --- | --- | --- | --- | --- |
| game traffic, host | UDP, bound `INADDR_ANY:33334` (`0x8236`), non-blocking | 33334 | host | tcp:`NPIMPublish` 10001f9a, tcp:10002269 |
| game traffic, client | UDP, bound `INADDR_ANY:0` (ephemeral) | any | client | tcp:`NPIMConnect` 1000169a, tcp:10001872 |
| file transfer listen | TCP, bound `INADDR_ANY:33335` (`0x8237`), non-blocking, backlog max | 33335 | host | tcp:`NPIMPublish` |
| file transfer | TCP, connects to host IP `:33335` | any | client | tcp:`NPIMConnectForXfer` 100017ab |
| LAN query out | UDP, `SO_BROADCAST`, to `255.255.255.255:33334` | any | searcher | tcp:10002ec6 |
| LAN reply in | UDP, bound `INADDR_ANY:33334`, non-blocking | 33334 | searcher | tcp:10002ec6 |
| LAN reply out | fresh UDP socket, to querier IP `:33334` | any | host | tcp:`NPIMReceiveFrom` 1000264c |

- **Game traffic is UDP, not TCP [sure].** `NESynchronousClient::Connect` (lle:10052573) asks for
  protocol kind 2, and the `NESynchronousServer` constructor (lle:10053460) publishes with kind
  2. In the DLL, kind 1 means `SOCK_STREAM` and kind
  2 `SOCK_DGRAM` (tcp:10001872 picks the socket type from it; tcp:`NPIMPublish` creates the
  stream listener only for bit 1 and the datagram socket only for bit 2). The TCP game paths
  (`NPIMAccept`, the stream branch of `NPIMSend`/`NPIMReceive`) exist but EE never selects them.
- No multicast. Discovery is a limited broadcast **[sure]** when the caller passes no adapter
  (tcp:10002ec6 converts `0xffffffff`); with an adapter index it targets that adapter's address
  instead **[likely]**.
- Winsock 2.0 is required (tcp:`NPIMActivate` 10001396 checks the version WSAStartup returned).
  Each socket is driven by `WSAEventSelect` on `FD_READ` (and `FD_ACCEPT` for the transfer
  listener) feeding engine events **[sure]**.
- `NPIMGetLocalAddress` (tcp:10001d52) finds the local address by `connect`ing a UDP socket to
  `128.127.126.125:7` and reading `getsockname`; no packet is sent **[sure]**.

## 2. Datagram encryption (every UDP packet) **[sure]**

Every datagram, discovery included, has the form `[k][E(bytes 1..n)]`: byte 0 is a key byte in
the clear, the rest is RC4-encrypted. Senders: tcp:`NPIMSend` 10002ae5 (client to host),
tcp:`NPIMSendTo` 10002cd1 (host to client), tcp:10002ec6 (query), tcp:`NPIMReceiveFrom` (reply).
Receivers decrypt in place before looking at anything: tcp:`NPIMReceive` 10002372,
tcp:`NPIMReceiveFrom`, tcp:10002ec6.

- **The key table.** At activation (tcp:`NPIMActivate` → tcp:10001e73, which Ghidra labels
  `NPIMGetStatus`) the DLL fills a 261-byte (`0x105`) table from the engine's `URandom`
  (`notes/random_maps.md`; lle:`URandom::Generate` 10002117) seeded with state `0xffffffff`,
  multiplier `0x343fd`, increment `0x269ec3`, modulus `0x80000000`: each byte is the draw
  (state / 2^31, as `f32`) times `255.0`, truncated toward zero. The table is the same on every
  machine: it is a constant a port can precompute. (The x87 multiply and the truncating
  conversion tcp:100045ff were read from the disassembly; the `255.0` is at tcp:1000519c.)
- **The key byte.** Per datagram, `k = trunc(254.0 × r + 1.0)` with `r` from a second `URandom`
  seeded with `TMGetTime` at activation (or 1 if that is 0); so `k` is 1..254 (constants at
  tcp:100051a4, tcp:100051a0). The receiver never needs this generator; any `k` in 1..254 is
  valid. `k = 0` would skip encryption on receive (tcp:100024ba tests it).
- **The cipher** (tcp:100025bb key schedule, tcp:100024ba stream): plain RC4. The key is the 7
  table bytes starting at index `k − 1`. The schedule and both indices restart for every
  datagram; bytes 1..n−1 are XORed with the keystream.
- **Where `k` goes.** The sender writes `k` over byte 0 of the exported message. That byte is
  the header field `recorded_games.md` calls "flag at `+0x0b`, always 0": on the wire it is the
  cipher key, and on import the receiver's message keeps `k` there, harmlessly.
- Transfer-socket (TCP 33335) bytes are **not** encrypted (tcp:`NPIMXferSendTo` 10002e0a,
  tcp:`NPIMXferReceive` 10002dba send and receive raw).

## 3. LAN session discovery

Both packets are datagrams in the section 2 form; offsets below are of the decrypted packet.

**Query** (searcher → broadcast `:33334`), exactly 67 bytes (tcp:10002ec6) **[sure]**:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 1 | key byte `k` |
| 1 | 1 | `0x15` |
| 2 | 65 | service name, NUL-terminated, then whatever was on the stack (send zeros) |

The service name is `"EEService"` (lle:`NESynchronousClient::SearchForGame` 100531f5 passes it
with `"Anything"`; the DLL's search thread sends the second string) **[likely]**: the thread
start tcp:100032c4 was not decompiled, but the host compares the query against its own
service name, which is `"EEService"` (lle:`NESynchronousServer` constructor 10053460).

**Reply** (host → querier IP `:33334`, from a fresh socket), exactly 136 bytes
(tcp:`NPIMReceiveFrom` 1000264c) **[sure]**:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 1 | key byte |
| 1 | 1 | `0x16` |
| 2 | 65 | service name (`"EEService"`), NUL-terminated |
| 67 | 69 | session (game) name, NUL-terminated (the host's published name, `NESynchronousServer + 0x70`) |

- The host answers only if the query's string equals its service name (`strcmp`), it is
  accepting new connections (`NPIMAllowNewConnections` flag), its "not listed" publish flag is
  clear and its "answer queries" flag is set (server object `+0x54`, `+0x55`, `+0x56`) **[sure]**.
- The searcher listens for 1000 ms (`TMGetTime` + 1000, polling with `Sleep(1)`, 512-byte
  buffer). A datagram counts only if it is 136 bytes with type `0x16`. Each new responder (by its
  address string) becomes a 0x54-byte record: the reply's source `sockaddr` at `+0x10`, the
  address as text (`inet_ntoa`) at `+0x20`, the service at `+0x30`, the session name at `+0x40`
  **[sure]**. How often the search thread repeats rounds is **[gap]** (tcp:100032c4).
- Before publishing a LAN game (publish flag `param_8` false), the host runs one search round and
  refuses to publish if a game with the same session name answers **[likely]**
  (tcp:`NPIMPublish`).
- Because the host's game socket is also `:33334`, game datagrams and discovery packets share a
  port; the type byte separates them. Clients drop 136/`0x16` and 67/`0x15` packets that reach
  their game socket (tcp:`NPIMReceive`) **[sure]**.
- Direct IP: with no discovery record, the client resolves the typed address
  (`gethostbyname`, then `inet_addr` + `gethostbyaddr`) and uses port 33334 (tcp:10001872)
  **[sure]**. With a record, it uses the recorded source address with the port forced to 33334.

## 3a. The WON LAN lobby (what "Other Multiplayer" uses) **[sure from traffic]**

The retail game's "Other Multiplayer" → LAN path does not use the section 3 discovery. It goes
through the WON lobby layer, configured by `WONLobby.cfg` beside the executable (missing from a
copy taken from the archives alone; it ships in the 1.13 patch data): `LanBroadcastPort: 8585`,
`LobbyPort: 33336`, `EEFileTransferPort: 33335`. A game hosted from that menu holds UDP 8585 and
UDP 33336 and nothing on 33334 (seen with `lsof` on the running original under Wine).

Captured with `tcpdump` from the original hosting a LAN game (Wine 11, macOS, 2026-11-25):

- **The host's announcement.** Every 15 s the host broadcasts a 3-byte UDP datagram from its
  port 8585 to `255.255.255.255:8585`: `02 38 82`, a type byte 2 and the lobby port as a
  little-endian `u16` (`0x8238` = 33336). It is not encrypted. It names no game: a listener
  learns only that a host is there and where its lobby listens.
- **Not yet seen on the wire:** the rest of the lobby needs a second copy on the same network to
  capture. Section 3b reads it from the code instead; every layout there awaits that capture.

So the port's section 3 query and reply (port 33334, "EEService") are not what a retail LAN host
answers in this mode; they may serve the direct-address path or the game once started **[gap]**.

**Read again for the port's WON host (2026-11-27, `lockstep::original_won`)**:

- **TCP on `LobbyPort` too [likely-sure].** The host's lobby socket is `BlockingSocket(0)`, and
  the listen helper 006ab6a0 calls `listen` only when the socket's kind is not 1 (the UDP kind
  `QueueSocket(1)` uses), so 33336 is both a UDP socket (pings, bound as soon as the WON screen
  opens: the first live run saw it on the login screen) and a TCP listener while hosting. The
  Wine `lsof` above listed only UDP.
- **The LAN version.** 00750d80 runs `Crc16Update` (0069c210) from 0 over
  `ProductName` then `LanVersion` into `+0xb6` (and over `ProductName` then `Version` into
  `+0xb4`). The table at `008bd670` is static in `.data` and begins `0000 8005 800f 000a`: the
  polynomial 0x8005, most significant bit first, unreflected. The PC's `WONLobby.cfg` has
  `ProductName: EmpireEarth` and no `LanVersion`; its `zzWONVersion.cfg` holds only
  `Version: 2.0.0.0`, NeoEE's `Version: 2.0.0.5`. The reader (part-067:12060) binds `LanVersion`
  with a null default, and once the files are read an empty `LanVersion` (`+0xb0`, its length) is
  assigned `Version` (00743dc0 **[sure]**, in a stretch Ghidra made no function of). So NeoEE
  announces `crc16("EmpireEarth2.0.0.5")` = 0x8b57 **[sure: a NeoEE host's answers captured
  2026-12-21, `01 3882 578b 00 0600 "testes" 00 00 0100 0a00 05 00 03`]**
  (`original_won::LAN_VERSION`), and base 1.13 0x8b49 **[likely: no capture]**
  (`BASE_LAN_VERSION`, which the port announces only when hosting for base clients). Until that
  capture this note and the port had the product name's CRC alone, 0x8d7d, so the port dropped
  every game NeoEE hosted and NeoEE dropped the port's summaries.
- **The network check** (007cb8e0) **[likely]**: for a LAN game the host compares bytes 2 and 3
  past `IPAddr + 0x16` of its own address (its host name resolved, 006accd0) and of the
  joiner's; `+0x16` is `sin_port` (006ad790 reads `sin_addr` at `+0x18`), so the bytes are the
  first two octets. A joiner outside the host's /16 gets status 3. A PC whose host name
  resolves first to another network (a Tailscale `100.x` address) may refuse LAN joiners.
- **The join reply lists everyone** (client side 007cc110) **[sure]**: the joiner finds itself
  by its id and the host by the host's id among the entries.
- **The room's records** (00792940, 00794530, 007944b0) **[sure]**: a player's record is
  `u16` the value the joiner sent with its room join (the game's `+0x64`, its ping), bool
  ready, then Empire Earth's player data (`u8` slot). The room reply is `u8 2`, `u16` status
  (written over a placeholder by 006a39b0), and on 0: `u16` count, per player `u16` client id
  and the record, then Empire Earth's state (006799d9). The room's own statuses come first:
  2 full, 3 in progress, 8 a name already in the room (with `AllowDuplicateNames` off, as
  shipped). Type 3 to everyone (the joiner too) is `u16` id and the record. The section 3b
  table's "`u16` id, bool ready" for a record is corrected by this.
- **Game data is unprefixed** (006a3920 with width 0) **[sure]**: a type 8 frame is the length,
  `08` and the room body.
- **Start** (007dac40) **[sure for the code, likely for the flow]**: a client's lobby ends with
  result 1, and 0067e140 calls `EELobbyJoinGame` (0067e310), which builds an `EEClient` and
  calls `NESynchronousClient::Connect` with the game's address as text (006ad790: its host
  name, else `inet_ntoa`) and `"EEService"`, then sends `ClientConnectionRequest` 0x22: the
  section 6 path to the host's UDP 33334. So a WON LAN game hands over to the same game protocol
  as `-joinbyip`, which `lockstep::original_host` already speaks.
- **Broadcast timing** (007cf980) **[sure]**: the 15 s tick sends type 2 when the last send is
  under 30 s old or there was none, and type 1 otherwise; with a 15 s period that is always type
  2, so browsers learn a game only from a type 1 answering their type 4 (sent to the asker's
  address and port from the 8585 socket, 007cf7b0).

## 3b. The WON LAN lobby protocol, read from the code

Addresses are in `Empire Earth.exe`. The classes are `WONAPI::LanLogic` (vtable `0083f878`, the
LAN browser and lobby), `WONAPI::PingLogic` and `PingGameOp` (the query), `WONAPI::StagingLogic`
(the game room) and `WONAPI::EELobbyGame` (vtable `008363d4`, Empire Earth's part of a game).

**Encoding** **[sure]**. Every WON message is built in a `WriteBuffer` and read from a read buffer.
Integers are little-endian (`u8` 006a3810, `u16` 006a3840, `u32` 006a3850; a bool is one byte
0 or 1, 006a3820). A string is a `u16` count of UTF-16 code units, then the units little-endian
(006a38e0 writes, 0069f5e0 reads). Nothing is encrypted or compressed: none of these paths goes
near the section 2 cipher. A `WriteBuffer` made with length width 2 is prefixed, when sent, with
a `u16` length that counts itself (finished by 006a39d0, which writes `0xffff` and a `u32` for
65535 bytes or more); width 0 means no prefix (any width but 1, 2 or 4 means none, as 3 does at
007d1820). A read past the end throws, and the handler drops the message (0069ef50).

**Configuration** (`EELobbyConfig`, 00757380 reader at part-067:12060) **[sure]**: `LanBroadcastPort`
(default 8585) at config `+0xdc`, `LobbyPort` (default 8888, 33336 in the shipped file) at `+0xe0`,
`PingCeiling` (default 1000, the ping wait in ms) at `+0xe4`, `NoPingInProgress` at `+0xdf`,
`CRCCheck` at `+0xd8`, `CDKeyCheck` `+0xd9`, `AllowDuplicateNames` `+0xe6`,
`AllowJoinGameWithoutPing` `+0xe8`, and the strings `ProductName`, `Version`, `LanVersion`.

### The broadcast (UDP, `LanBroadcastPort`)

A UDP socket (`QueueSocket(1)`) is bound to the broadcast port as soon as the LAN screen opens,
whether hosting or browsing (007d0660). It receives datagrams of up to 1024 bytes (`RecvBytesFromOp(0x400)`)
and dispatches on the first byte (007d0380). No length prefix **[sure]**:

| Type | Body | Sent by | Meaning |
| --- | --- | --- | --- |
| 1 | `u16` lobby port, then the game summary (below) | 007cf7b0 | a game, in full |
| 2 | `u16` lobby port | 007cf980 | the host is still there (the captured `02 38 82`) |
| 3 | `u16` lobby port | 007cfb90 | the game is gone |
| 4 | nothing | 007d0660, 007ce410 | who is hosting? |

- **When** **[sure]**: on opening the screen, a browser broadcasts type 4 (007d0660). A 15 s timer
  (007d0520 arms it, callback 007cfd60) makes a host send type 2, or type 1 if its last send was
  30 s or more ago (007cf980); a fresh host starts with "never sent", so it sends type 2. Only a
  host of a LAN game (game type 1) sends, and only while its broadcast socket is open (007cf780).
  A host answers a type 4 with a type 1 sent to the asker's address and port (007cfe10). Type 3 is
  sent when the host stops (007cfb90) **[likely: caller not traced]**.
- **Listening** **[sure]**: the game is keyed by the sender's IP with the port replaced by the
  announced lobby port (006ad760). Type 1 parses the summary into the game record (007cfe30); a
  summary that fails (a different version, below) drops the game, otherwise the game is added or
  updated and stamped with the time. Type 2 only refreshes the time of a game already known
  (007d0040): a listener that missed the type 1 learns nothing from it. Type 3 removes the game
  (007d01d0). Each 15 s tick also drops games not heard for 30 s (00793d50 with 30, from 007cfd60).

**The game summary** (written 007922b0, read 007923e0; for a LAN game, type 1) **[sure layout]**:

| Field | Meaning |
| --- | --- |
| `u16` | LAN version; the reader drops the game unless it equals its own (00746840) |
| `u8` | in progress (game `+0x13`, set at start, 007dac00) |
| string | the game's name |
| `u8` | a value the reader clamps to 0..4 (game `+0x30`) **[gap: meaning]** |
| `u8` | flags: bit 0 a password is set **[likely]**, bits 1 and 2 two more game flags **[gap]** |
| `u16`, `u16` | game `+0x24` and `+0x28` **[gap: likely player count and limit]** |
| 3 × `u8` | Empire Earth's options 4, 0 and 2 of its 16 (`EELobbyGame` slot 20 at 00679507, read by slot 22 at 00679545) **[gap: which settings]** |

The LAN version is a CRC-16 (table-driven, initial value 0, routine 0069c210) over the bytes of
`ProductName` then `LanVersion`, kept at lobby `+0xb6` (00750d80) **[sure]**; 3a has its table
and the values.

### Querying a host: the ping (UDP, `LobbyPort`)

Details come from a ping to the game's lobby port over UDP (`PingGameOp` 007d13c0, sent and
retried by `UDPManagerSendRecvOp`), not from the lobby connection. That is the UDP 33336 `lsof`
showed. No prefix, no encryption **[sure]**:

- **Query** (5 bytes): `u8 7`, `u16` ping id (a counter, 007d1cd0), `u8` game type (1 for LAN),
  `u8` flags: bit 0 "send the summary" (set for game type 3, whose summary no broadcast carried),
  bit 1 "send the details" (set when the player asks for them).
- **Reply** (007d1820, host side 007d1990): `u8 8`, the `u16` ping id echoed, `u8` the query's flags
  masked to bits 0 and 1, then the summary if bit 0, then the details if bit 1, sent to the query's
  source address (006b3530). The host answers only while hosting with the same game type, and not
  at all once the game is in progress if `NoPingInProgress` is set.
- **Details** (`EELobbyGame` slot 21 at 00679590, read by slot 23 at 0067962e): the 16 option values,
  each a bool byte, a `u8` or a `u16` by the width table at `0094371c` (filled by 006792e3: options 0
  to 8 and 10 a `u8`, 9 a `u16`, 11 to 15 a bool; section 3c) **[sure]**, then a `u8` count and
  that many player names (strings).
- The client waits `PingCeiling` ms (5000 without a config) and records the round trip in the game
  (`+0x64`; the values `0xfffd` to `0xfffe` mark pending and failed) **[likely]**.

### Joining: the lobby connection (TCP, `LobbyPort`)

The host listens on TCP at the lobby port (`LobbyLanSocket`, a TCP `BlockingSocket`, bound and
`listen(1000)` at 007ce920). Every message is a `u16` length that counts itself, a `u8` type and a
body (`WriteBuffer(2,1)`) **[sure]**. The host also delivers its own messages to itself, skipping the
prefix (007cd790).

- **1, join request** (client, 007ceea0) **[sure]**: string the player's name, string the password.
- **2, join reply** (host, 007cb8e0; client 007cc110) **[sure]**: `u16` status. 0 accepts and goes on:
  `u16` the host's client id, `u16` the new client's id, `u16` count, then per client `u16` id and
  string name. 2 means a wrong password: the client asks for one and connects again. 3 is a refusal
  after an address check on LAN games that this reading did not settle **[gap]**.
- The host numbers clients from 1, skipping 0 and `0xffff` (007cb290), then tells everyone else
  **3, client joined**: `u16` id, string name (007ccc50 sends to all).
- **4, client left**: `u16` id (007cd200) **[sure layout; sender not traced]**.
- **5, chat** (client to host, 007ce0c0): `u16` flags, string text, `u16` target id. The host relays it as
  **6** (007cd2e0): `u16` flags, `u16` sender id (from the connection, not the message), string text,
  `u16` target. Flag 4 is a whisper, sent to the target and the sender only, and to nobody when no
  client has the target's id; flag `0x100` limits it to the sender's team (007909e0: a client with
  a seat, which is the sender itself, 00794560, or shares its team, team 0 being none,
  `EELobbyPlayer::IsTeammate` 0068011f). The host's own client is sent to as any other, so its
  player sees only what was for it **[sure]** (`LanHost::relay_chat`); flag 2 is a third kind (an emote?) **[likely]**. The host's
  own line is a 5 too: its send (007ccb00) hands it to the host's own receipt (007cd790) with
  the host's client (`+0xb0`), so it goes out as a 6 under the host's id **[sure]**.
- **8, game data**: an opaque body for the room, sent client to host (`LanLogic` slot 9), host to
  everyone (slot 10) or host to one (slot 11) **[sure]**.
- **7, keep-alive**: no body. The timer (007cb7a0, handler 007cb660) has a client send it after
  120 s without sending, and a host close a client whose last receipt (stamped 007cc420) is more
  than 300 s old **[sure]**.

**The room, inside type 8** (`StagingLogic`, dispatched at 007dacd0 on the body's first byte)
**[sure layouts unless marked]**. Until the client's join is accepted it handles only type 2.

| Type | Body | Direction |
| --- | --- | --- |
| 1 | join: `u16` (the game's `+0x64`, likely the ping), string the version, `u32` the version number (00792690, `EELobbyGame` slot 13) | client to host |
| 2 | `u16` status; if 0, `u16` count, then per player `u16` id and the player's record (00792c00, read 00792cb0) | host to joiner |
| 3 | `u16` id, the player's record (007da430) | host to the others |
| 4 | bool ready | client to host |
| 5 | `u16` id, bool ready (007da7a0, applied 007da8a0) | host to all |
| 6 | the game was closed: leave the room (007daaf0, from the staging dispatch's jump table at 007dae78; a client not hosting leaves with `FUN_007dbde0(0)` and a message) | host to all |
| 7 | start the game (007dac40) **[likely]** | host to all |
| 8 | `u16` the client's ping (007dc180, from the client's `+0x64`, as in the join) | client to host |
| 9 | `u16` id, `u16` that player's ping (007da950, 007daa40, into the record's `+8`) **[likely]** | host to all |
| 10 | `u16` id, bool banned (written 007dc270, read 007dac80, acted on 007dbf90): the player is kicked or banned; the one named leaves | host to all |
| 0x64..0x6a | Empire Earth's room messages (`EELobbyGame` slot 24, 00679cb2; section 3c) | both |

A player's record is `u16` id, bool ready, then Empire Earth's player data (00794530 and its
virtual). Empire Earth's player data is one `u8`, the player's slot of eight (`EELobbyPlayer`
slot 1, 006800f8, into `+0x10`), which a joiner uses to seat each listed client (00679a25) **[sure
for the read]**.

**Hand-over**. Type 7 sets the lobby's state and posts an event (0074dab0). On the host, Start
runs `EELobbyHostGame` (0067d797): it builds an `EEServer`, fills the game's options and blocks
from the room (section 3c) and sends itself a `ClientConnectionRequest`; how the clients then
connect is not read **[gap]**. The join's version string and number are the same globals the
game's own connection request carries (section 6, `DAT_00913260`, `DAT_00919868`), which suggests
the game proper runs on the section 4 transport (`TCP Protocol.dll`, 33334) after the lobby; a
capture of a started game settles it. `EEFileTransferPort` 33335 serves `EELobbyFileTransfer`
(scenario files) **[likely]**.

### Version checks

- **Browsing**: a summary whose LAN version differs is dropped, so a host of another version never
  shows (007923e0) **[sure]**.
- **Joining the room**: the host compares the joiner's version string, then its version number,
  then looks for a free slot of eight (`EELobbyGame` slot 14, 0067984f). The status is 0 for room,
  `0x2711` for another version string, `0x2712` for another number, 2 or `0x2710` for no free slot
  (slot 25 at 006797a3 turns those into messages) **[sure]**.
- **`CRCCheck`** gates computing a checksum for WON authentication once (00746750); with it off, as
  shipped, nothing is checked. Authentication (`PeerAuthOp`, `GetCertOp`) is used only for game
  type 3 with a CD key (007ce920, 007ceea0) **[likely]**.
- **`AllowJoinGameWithoutPing`** applies only to Internet games (type 2) not yet pinged
  (007db860): it lets the player join after a prompt instead of pinging first **[likely]**. LAN joins
  do not consult it.

## 3c. Empire Earth's room: the agreed game (`EELobbyGame`) **[sure unless marked]**

Ported as `lockstep::original_room`. The room is what the players agree before Start: 16 game
options (`+0x80`) and 8 player slots (`+0xc0`, 0x18 bytes each). The host plays from slot 0,
which nobody may change.

**Options**, by the controls the options panel binds (0067ad51), their limits (`DAT_009436dc`,
values must be below) and widths (`DAT_0094371c`), both filled by 006792e3:

| # | Control | Limit | Width | Game option at the hand-over (0067d925) |
| --- | --- | --- | --- | --- |
| 0 | GameTypeCombo | 3 | u8 | `+0x3d8`: 0 random map, **1 saved game (2), 2 scenario (1)** |
| 1 | MapSizeCombo | 6 | u8 | `+0x3dc` |
| 2 | MapTypeCombo | generator count | u8 | `+0x3a8`: the generator's name, or the game file's name |
| 3 | ResourcesCombo | 5 | u8 | `+0x3ec` |
| 4, 5 | StartingEpochCombo, EndingEpochCombo | 15 | u8 | `+0x3e0`, `+0x3e4` |
| 6 | GameVariantCombo | 2 | u8 | `+0x3e8` = value + 1 |
| 7 | DifficultyLevelCombo | 3 | u8 | `+0x3f8` |
| 8 | GameSpeedCombo | 4 | u8 | `+0x3d4` |
| 9 | GameUnitLimitCombo | 1201 (NeoEE 4001, and the port) | u16 | `+0x3f0`; entry `i` is `(i + 1) · 50` |
| 10 | WondersCombo | 7 | u8 | `+0x3f4` |
| 11 | RevealMapCheck | 2 | bool | `+0x403` |
| 12 | UseCustomCivsCheck | 2 | bool | `+0x406`: civilization point limits (`EECivilization::CanAfford` 005219f8 ignores them when clear). Earlier read as "team islands" |
| 13, 14 | LockTeamsCheck, LockSpeedCheck | 2 | bool | `+0x401`, `+0x402` |
| 15 | VictoryCheck | 2 | bool | `+0x400` |

The hand-over also sets cheats (`+0x404`) to 0 and `+0x408` to 1; record (`+0x405`) and `+0x407`
keep the options the game held. Received values are read signed (a byte or word with its top bit
set fails the limit and is dropped). Changing the starting epoch past the ending one raises the
ending one, and lowering the ending one below the start lowers the start, unless the start is 14
(random) (0067a268).

**Slots**: six option bytes (`+5..+10`), the seated client (`+0xc`) and, for an absent player, a
kept name (`+0x14`). Option 0 is the state: 0 open, 1 computer, 2 closed, 3 human, 4 absent (a
saved game's player who left, whose slot only the same name may take). Then team (0 none),
colour (0..15), citizens (CitizenCombo, default 5, shown as value − 1), observer (ObserveCheck)
and the game file's download percent (default 100). Humans and absent players not observing hold
colours; a joiner takes the lowest colour nobody else holds, and after a game state that names a
file each slot in order takes a free colour (an earlier slot gives way first).

**Messages**, each the body of a lobby game-data message (type 8), first byte the type:

| Type | Body after the type | Direction | Effect |
| --- | --- | --- | --- |
| 0x64 | u8 option, the value at its width | host to all | stored within the limit (0067a175) |
| 0x65 | u8 slot, u8 option, u8 value | host to all, or to one | a slot option changes (00679ffc) |
| 0x66 | u8 option, u8 value | client to host | asks for its own slot's option (00679ec1) |
| 0x67 | options, then per slot six bytes and, for a human slot, its client's u16 id; then the game file if option 0 is set | host to all | the whole state (0067a36e) |
| 0x68 | u8 slot, bool connected | client to host | relayed as 0x69 if the slot's client sent it |
| 0x69 | u8 slot, bool connected | host to all | the connecting dialog's row |
| 0x6a | none | host to all | the host gave up connecting |

The join reply carries the same state without the ids (006799d9). The game file is a string, a
`u32` size, a `u32` checksum and the `u16` file-transfer port (00678e2e).

**Who may change what** (0067a4e6, 00679ec1). The state is the host's alone, never slot 0's, and
changing a seated client's state removes it. Team, colour, observer and download are the slot's
own player's, or the host's for a slot without a person; citizens are the host's. A colour must
be free. The host broadcasts 0x65 and applies it when its own message comes back; a client sends
0x66, which the host grants (0x65 to all) for team, observer, download and a free colour, and
otherwise answers with the current value to the asker alone.

**Start** (006790c9). The host may not start when everyone who plays (humans not observing and
computers) is on one team other than 0, or nobody plays. Then each human slot has a row in the
connecting dialog (0067748c), slot 0 connected at once; each client reports 0x68 when it reaches
the game, the host relays 0x69, and the phase ends when every row is connected (006776b5).

**Blocks** (0067d57f, 0067d613). The sixteen game blocks start from defaults (open, `+0x36` 1);
for each of the eight slots: open or closed gives a closed block (4); a computer gives kind 0 with
team and citizens but colour 0; a human kind 1 with colour, team and citizens, or kind 2 with
none of them when observing, and its name; an absent slot keeps the open kind. Occupied blocks
clear `+0x35` and `+0x36`; the local slot's block sets `+0x34`; a file game copies each kind into
the saved kind. Blocks 8..15 are closed.

## 3d. The room's game file (`EELobbyFileTransfer`, TCP `EEFileTransferPort`)

A room that plays a scenario or a saved game names the file in its state (00678e2e: the name,
the size, the checksum word and the port); a joiner without it fetches it from the host. Ported
as `lockstep::original_transfer` (the decisions), `lan::transfer` (the sockets) and
`crates/app/src/won/lan/files.rs`.

- **The port.** The lobby's `EEFileTransferPort` (+0xf8 of its settings, 33335 in NeoEE's
  `WONLobby.cfg`), or 0x22b9 when no lobby is open (0067c5b2) **[sure]**.
- **The host serves** when it chooses the file (`SetGameFile` 00678cdf with its serve flag;
  `ReadGameFile` 00678e90 at a joiner passes 0): `Serve` (006783e2) stops any old server, opens
  a `QueueSocket`, listens on the port with a backlog of 1000 (`FUN_006ab6a0(1000)`) and accepts.
  Each accepted connection (`OnClientAccepted` 0067828b, when the accept succeeded: the op's
  status `+0x34` zero and not killed, 0067835c) goes into the client set with a close
  completion and is sent the file by `SendFileOp` (00677e65): `fopen`, then `ReadChunk`
  (00677f6f) reads 0x2000 bytes into its buffer and `Continue` (00677fec) writes them, reading
  the next chunk when the buffer is drained, until a read returns nothing; the file closes and
  the op ends. A close op follows. **No header, no length and no checksum on the wire: the
  file's bytes as they are** **[sure]**. The host stops serving when Start goes through
  (`TryStartGameHook` 006790c9 calls 00678f7b first) or the room ends.
- **The joiner** (`StartTransfer` 00678fe0, after every state that names a file): drops any
  running download (`CloseClients` 00678519), builds the local path `data\Saved Games\` plus the
  file's name (`EELobbyFn2988E9` 0067f1e5, the same folder for scenarios and saved games), reads
  that file's size and its saved-game header's word (`SetPath` 0067817b, zeroing both first;
  `EELobbyGetSavedGameInfo` 0067e829 sets the size once the file opens and the word only when
  the header loads), and compares both with the room's (`IsFileHere` 00678232). Here: the room's
  `+0x7c` is set and its own row's option 5 becomes 100. Not here: option 5 becomes 0 and
  `Download` (00678552) starts: the progress clock (`+0x64`) set to `GetTickCount`, a
  `QueueSocket` connected to the host's address at the file's port, a receive op writing to the
  local path, with a progress completion (`FUN_006af750(..., 10000)`, the step's unit not read
  **[gap]**) and an end completion.
- **Progress** (`OnProgress` 00678377): only when more than 999 ms have passed since the last
  report, `UpdateTransferProgress` (00678f88) with the bytes received and the room's size: equal
  makes the row 100 and the file here, else the truncated percent (`Room::transfer_progress`).
  **The end** (`OnFileReceived` 006783b5): when the op succeeded, the room's size is reported as
  received, so the row says 100, without reading the file again **[sure]**. A row's change is
  the joiner's own option: a 0x66 to the host, granted for everyone as 0x65 (00678fc6, section
  3c). The receive ends when the host closes **[likely: the op is built with no length]**.
- **Ready** (`EELobbyGame` slot 10, 0067908f): a joiner may not say it is ready while its room
  plays a file that is not here (`Room::may_be_ready`) **[sure]**.
  A game option (0x64), a whole state (0x67) or a row's citizens (0x65, option 3) takes
  everyone's Ready back: each machine clears its own list as it hears it (`FUN_0074c550` to
  007dab30), and no type 5 says so **[sure for the read]** (`original_room::clears_ready`). Until
  2026-12-23 the port kept them, so a joiner went on showing a tick the others no longer saw, and
  its next press said "not ready".
- **NeoEE.** The game's own transfer connection (`TCP Protocol.dll`'s `NPIMConnectForXfer`,
  section 6) fails in NeoEE (`notes/neoee_join.md` 3); this one is the lobby's (`WONAPI`'s
  sockets), whether NeoEE keeps it is not yet seen on the wire **[gap]**.
- **The port's own room** (`lockstep::lobby_file`, and the app's `room/file.rs` and
  `room/start.rs`) kept these rules over a transport of its own and started a room's file game
  in every peer; it went on 2026-12-14 (port/noroom, `notes/interface.md` 8.1). `lockstep::lobby_file`
  remains in the crate, no longer used by the app.
- **The port's choices.** A name with folders in it keeps its last component, and one with a
  drive or backslash is refused, so a host cannot write outside the folder **[port]**; the
  joiner's game looks in the download folder first, then the scenario folders.

## 4. Framing on the wire **[sure]**

- **One message per datagram. No length prefix, no sequence number, no checksum, no
  compression.** The datagram is the exported `NEMessage` (header + body, `recorded_games.md`
  section 5) with byte 0 replaced by the key byte and the rest encrypted.
- The receiver decodes by type alone: `NEMessage::ConvertMemoryToMessage` (lle:1004cfee) indexes
  `sConstructors` by byte 1; the datagram length is not checked against the message.
- Receive buffers: the client reads at most 576 bytes (`0x240`, lle:`NESynchronousClient::Receive`
  10052d3f), the host at most 512 (`0x200`, lle:`ProcessPendingPlayerInputs` 10054652). A longer
  datagram is dropped whole: `recvfrom` into a smaller buffer fails, tcp:`NPIMReceiveFrom`
  1000264c returns 1 for any error, and `ProcessPendingPlayerInputs` handles a message only
  after 0. A CT stays within 0x23f, so an input over 534 bytes (0x23f less the CT's 13 and
  0x1c) never fits one, and what is queued behind it waits for good (`SendCommunicationsTick`
  lle:10054ab8); the port's host refuses such an input of its own **[port]**.
- The client accepts datagrams only from the host's address and port (tcp:`NPIMReceive`
  10002372; the port: `lan::game::Joined::receive`, which lets the answer to a connection or
  reconnection request name the host's port, for NeoEE's `punch_hole`, and nothing else). The
  host maps a datagram's source `sockaddr` to a client index (tcp:`NPIMReceiveFrom`); an unknown
  source is admitted only if the message is at least 4 bytes, its type is `0x22` (connection
  request) or `0x37` (reconnection request), new connections are allowed and the source port is
  non-zero. Anything else from a stranger is dropped.
- **The host overwrites header byte 3 (originating slot)** of every received message with that
  client index (lle:10054652), so a client's own claim is ignored. Messages the host makes itself
  carry `0xfe` there (lle:`ProcessLocalUserInput` 10054578); `RecordPlaybackCallback`
  (lle:100548c1) routes on that value.
- **Header byte 2** (for-specific-slot) is set by the sender: `0xff` means everyone.
- File transfer (TCP 33335) carries fixed 1033-byte `NEMXferMessage` frames back to back, no
  prefix: the reader accumulates exactly `ExportSize` = `0x409` bytes per frame
  (lle:`NESynchronousClient::Receive`).

## 5. Serializing a message (vtable) **[sure]**

`NEMessage` derives from `UReferenceCounter` (`+0x04` is the reference count). Object layout:
`+0x08` type, `+0x09` for-specific-slot, `+0x0a` originating slot, `+0x0b` the byte that becomes
the cipher key (lle:`NEMessage::NEMessage` 1000848c). Virtual slots used by the transport:

| Slot (offset) | Method | Role |
| --- | --- | --- |
| 1 (`+0x04`) | (unnamed) | "may be sent now", checked before any send (lle:10052903, lle:10054578) **[likely]** |
| 2 (`+0x08`) | `GetCanSendWhilePaused` | lle:10008103/10008106 |
| 3 (`+0x0c`) | (unnamed) | lets a client message through the rate limit (section 6) **[likely]** |
| 4 (`+0x10`) | `GetSendToAllAndWaitMessageID` | id for acknowledged broadcasts (lle:100084ba) |
| 5 (`+0x14`) | `IsResponse` | does a received message answer this one (e.g. lle:1004e201) |
| 6 (`+0x18`) | `ExportMessage(u8**, u32&)` | allocates `ExportSize` bytes, writes header then fields |
| 7 (`+0x1c`) | `ExportSize` | exact byte count (every exporter asserts it) |
| 11 (`+0x2c`) | (release) | drop a message not sent (lle:`NELagLossSimulator::Send` 1004cf9b) |

- `ExportHeader`/`ImportHeader` (lle:1004d025, lle:1004d071) write/read the four header bytes;
  every body follows at offset 4.
- Scalars are copied raw from the object: **little-endian**, no alignment. Booleans are one byte.
- Strings (`UWideString::Export`, lle:10080eff) despite the name are narrow multibyte text: a
  `u32` count = text length + 2, the text bytes, then two zero bytes. `GetExportSize` is length
  + 6; `Import` (lle:10081146) copies `count` bytes after the prefix.
- Engine message bodies not in `recorded_games.md` (exporters at lle:1004d6ef..1004f00f):

| Type | Message | Body after the header |
| --- | --- | --- |
| 0x20 | AddPlayer | `u8` player index, string name |
| 0x21 | AddPlayerResponse | none |
| 0x22 | ClientConnectionRequest | `u8` behind-firewall, string version, string player name, `u32` content checksum |
| 0x23 | ClientConnectionRequestResponse | `i32` result, `u8` your lobby block (`+0x28`), `u8` your slot, `u32` current CT, string version |
| 0x24 | ClientDisconnectionNotification | `u8` is-exiting |
| 0x25 | ClientDisconnectionNotificationResponse | `u32` |
| 0x26 | CommunicationsTick | `u32` CT number, `u8` PTs to perform, `u8` PTs per second (`+0x20`), `u8` generate checksum, `u8` dump world, `u8` n, n whole messages |
| 0x27 | CommunicationsTickResponse | `u32` (`+0x1c`), `u32` CT number, `u16` (`+0x24`), `u8` n, n whole messages |
| 0x29 / 0x2a | PlayerConnectionCheck / Response | `u32` host time |
| 0x2b | RemovePlayer | `u8` slot, `u8` player out of sync, `u8` game exiting, `u8` was booted |
| 0x2d / 0x2e | StartGame / Response | `u32` |
| 0x2f / 0x30 | StopGame / Response | none |
| 0x31 | WorldDatabaseChecksum | `u32` CT, `u8` dump |
| 0x32 | WorldDatabaseChecksumResponse | `u32`, `u32` |
| 0x33 / 0x35 | PauseGame / UnPauseGame | `u32` id, `u32` |
| 0x34 / 0x36 | PauseGameResponse / UnPauseGameResponse | `u32` id |
| 0x37 | ClientReconnectionRequest | `u32`, `u32` |
| 0x38 | ClientReconnectionRequestResponse | `u32`, `u8` slot, `u32` CT |
| 0x39 | ClientRequestPause | none |
| 0x3a | ServerIsAlive | none |
| 0x3b | XferMessage (TCP only) | `u8` kind, `u32` data size, 1024 data bytes |
| 0x3c | XferStatus | `u8` slot, `u8` percent, `u32`, `u8` status |

Getter offsets confirm the 0x26 and 0x2b field names (lle:10008feb..10008ff7, 100095fe..1000960a).
`NEMPhysicsTick` (0x28) is local to a machine: its `ExportSize` is folded with 12-byte messages
but it writes 11, so it is never sent **[likely]**. The CT response's `+0x1c` and `+0x24` come
from the client's `+0x10` and `+0x14` (lle:10052a16): probably its checksum and a timing value
**[gap]**.

Game messages (0x41..0xfd) all go through one builder (ee:`InstallGameMessageBuilders`
004b18a8, ee:`EEMessage::Create` 004b1b31). The ones `recorded_games.md` left out:

| Type | Message | Body after the header and the common `u8` (`+0x0c`) |
| --- | --- | --- |
| 0x5a | EEMChat (ee:004b4d5e) | `u8` (`+0x24`, recipients **[gap]**), string text |
| 0x7d | EEMInGameChat (ee:004b7ab1) | string text |
| 0x6a | EEMPlayerSlotInfo (ee:004baec8) | `u8`, `u8`, `u8`, string |
| 0x5b | EEMFullPlayerInformation (ee:004bac63) | `u32`, `u32`, `u32`, string, `u32`×4, `u8`, `u8`, `u8` |
| 0xa9 | EEMFullGameOptions (ee:004b64ee) | `u8`×3, `u32`×5, `u8`, `u8`, `u32`, `u8`, `u32`, `u8`, `u32`×2, `u8`, `u32`, string |

Field meanings for these are **[gap]**; `notes/players.md` and the scenario notes are the place
to match them against.

## 6. Connection handshake and version check

**How `-joinbyip` reaches this path** **[sure unless marked]** (full reading in
`notes/parity.md` §7, the `joinbyip` paragraph). `CommandLineJoinByIp_0052290d` fires the main
screen's Multiplayer button event (`EEUIEMSEMultiPlayer::ProcessEvent` 005d1653), which always
queues the WON lobby (ee:`QueueLobbyAction_0067dcfb` with ee:0067dd3f), and only then queues
`EEAJoinOrHostAGame(2, name, address)`. `EEUserInterface::ProcessActions` (ee:006608d7) runs
them in order, and the lobby runs modally inside its action (ee:0067e140 → ee:0074da20 →
the window loop ee:00719870) until `0074dab0(result)` ends it. Until then the game holds only
the WON lobby's UDP socket on `LobbyPort` 33336 **[likely]** and sends nothing on 33334 (seen in
the first live run, 2026-11-27). The Back button of the first WON screen (`LoginScreenBack`,
command `0x30d46`, handler ee:007cad60) returns 0, the lobby closes (ee:`FUN_0067c58f`), and
the queued join runs: the steps below, to ADDRESS:33334 over UDP, with no WON traffic at all.
A failing `Connect` is silent (no message), so after Back a stall on the main screen means the
address did not resolve or the datagram did not arrive.

**Why Back minimizes the game instead (second live run, 2026-11-27) [likely].** The WON lobby
runs on the interface thread, inside the queued lobby action, and makes its own top-level
window there (007bc950 area, `CreateWindowExA` with class `WndClass_%d`): with the game in its
full-screen mode (`DAT_0091945a` set, the case under dgVoodoo whatever dgVoodoo's own setting)
the lobby passes WON window flags `0x22` (0067de3e), so the window is a captionless
`WS_POPUP` **owned by the game window**, which belongs to the main thread. A click on it
activates a window of another thread, so the game window gets `WM_ACTIVATEAPP` false, and
`GameWindowProc` (006622dd, the `0x1c` branch) answers that with `CloseWindow` (minimize) on
its own window, unacquires the keyboard and mouse and posts 0x402 to the interface thread;
the owned lobby window hides with its owner. Restoring posts 0x404 and shows both again,
unchanged: the click never reached the button. Nothing in the deactivate path is
configurable (`+0x5f` is the quitting flag, set by message 0x12/0x401), the WON screen cannot
be skipped (`FUN_0067f2a5(0)` returns 1 whatever the state), and `-hostgame` queues the same
Multiplayer event first (`CommandLineHostGame` 005227e4), so it waits behind the same screen.
Every WON button is behind the same click, LAN included. In the game's windowed mode
(`DAT_0091945a` clear) the lobby window is a captioned window owned by nobody and the game
window is hidden while it shows (`EELobbyShow`), so a click would not hide it; where that flag
comes from was not found (no direct write in `.text`) **[gap]**.

Client side (ee:`EEAJoinOrHostAGame::Execute` 00402bb8; the command line's `-joinbyip "PLAYER"
"ADDRESS"`, 0052290d, runs it with 2 and the address, `-hostgame "PLAYER" "GAME"`, 005227e4,
with 0, which builds an `EEServer` instead, `ParseCommandLine_00522a36`; the port takes both
into its LAN screen, `app::command_line`):

1. Pick a discovered game whose service is `"EEService"` and name matches, or a typed address;
   `NESynchronousClient::Connect` opens the UDP socket (section 1) **[sure]**.
2. Build `ClientConnectionRequest` (0x22) with the player name, the version string
   (ee:`DAT_00913260`), the content checksum (ee:`DAT_00919868`) and a behind-firewall flag; hand
   it to `SendStartConnectMessage` (lle:1000a278) and send it with for-slot `0xff` **[sure]**.
3. Retries (lle:`NESynchronousClient::Main` 100526f0): if no answer in 10 s, resend the same
   request, then every 5 s, until `SetMaxNumConnectionTrys` attempts; then report failure
   **[sure]**. Any `0x23` stops the timer (`SendEndConnectMessage`, lle:1000a29d).
   The client tells the game through its slot 16 (`EEClient::ShowConnectFailure` 004afee1)
   **[sure]**: 1 when the first request goes out (`SendStartConnectMessage` lle:1000a278; outside
   the network mode the box 0x7c68, "Connecting to server...", with no button), 0 when the last one
   went unanswered (`Main`: the count `+0xd4` reaches `+0xd0`; in the network mode the lobby's
   host is told the joiner failed, 0067c6a0, otherwise the box 0x271c, "Could not connect to the
   selected game..."), 2 on the thread's third event, which 004afee1 ignores. Nothing calls it
   with 4, the "%s Retry: %d times" box. Every join sets the network mode before it connects
   (00402e2b; "Two modes" below), `-joinbyip` too, so neither box is ever seen and a join by
   address that fails says nothing at all **[sure]**. The port: a LAN joiner that gives up tells
   its room's host (`won::game::gave_up`); one joined by address, which has no room, shows
   0x271c (`won::lan`) **[port]**.
4. On `0x23` (lle:`ProcessMessage` 10052b68): if "your slot" is not `0xff` the client adopts it
   as its originating slot and opens the transfer connection (TCP 33335); if the result is 1 it
   sets its CT counter to "current CT − 1", so the next CT it accepts is the current one
   **[sure]**.

Host side (ee:004c26ff, `EEHost` handling of 0x22, reached through `ProcessPendingPlayerInputs2`
lle:100546ab, which first registers the client's slot with the message manager):

| Result | Meaning | Test |
| --- | --- | --- |
| 4 | wrong version | request's version string ≠ the host's (`UWideString !=`) **[sure]** |
| 8 | different game data | request's checksum ≠ the host's **[sure]** |
| 0x2751 | game already started | the EE host's game-state byte (`+0x174`) is 1; the start code sets it to 2 **[likely]** |
| 2 | name taken | a player in an open/occupied slot has the same name, case-insensitive (`_mbsicmp`); in the single-player mode only (below) **[sure]** |
| 3 | no room / not invited | over the network, no person's block of that name; in the single-player mode, a saved game (`DAT_00918bf4` 2) that does not hold the name, or no open block **[sure]** |
| 1 | accepted | a slot was free; the response carries it **[sure]** |
| 0 | join complete | sent inside a CT after the join's lobby messages (`notes/network_messages.md` 6.2) **[sure]** |

On any refusal the host sends the response to that client index and unregisters the slot.

**Two modes** **[sure, read 2026-12-12]**. `DAT_00918c24` (`FUN_0067f2a5`), the byte `+0x408` of
the game options at 0091881c, chooses them. Only the single-player starts clear it by name
(005d77db, 005d817a), and every way to a game over the network sets it (00402bb8, 0067d925,
0067e310). Copies of the whole options write it too: `AssignChecked` (00524b8f) takes the byte
of its source, and `SetLobbyDefaults` (00524ed6) clears it. The defaults are set as the program
starts (005371f0) and by the single player's starts and loads (00522001 the command line's,
005d7893, 005d872b, 00660109); the network's ways copy the defaults first and set the byte after
(00402e20, 0067d954, 0067e428). So the byte is set in every game over the network. So over the
network a joiner is always seated by its name in a person's block from block 1 (the host's own
in block 0), with the ready byte set, no file is sent, and results 2 and 3's reserved names
cannot come up. The rest of 004c26ff is the single-player lobby's: the host's own connection
sets the sixteen blocks up (each in its colour of `DAT_008a55f0`, the first two open or as they
were, the others closed) and takes the first open one with the request's name, civilization,
colour and team. The port's server does the first (`lockstep::original_server`), its setup
screen the second (`setup::Setup::new`).

What else follows from the mode **[sure]**. The client opens the original's setup screen (form
0x1a) only with the flag clear, at either of its two openers (a client's 0x23 result 1,
`EEClient::HandleMessage` 004b0580, and the host's own 0x23 result 0,
`EEServer::FilterPlayerInput` 004c3b92), so in a game over the network that form never shows and
nothing that belongs to it is ever seen or sent:

- its chat, 0x5a (`EEUIELEChat::ProcessEvent` 005c9ad2 sends it, `EEMChat::Execute` 004b4cf7 shows
  it), and alone the form hides its chat (`notes/interface.md` 8);
- its lag light (`ShowLagStatus` 0066218b, `dbuicontrols` 3296): a person alone never lags;
- the game connection's file transfer: a host starts one (`XferFileToClient`) only in 004c26ff's
  single-player branch and for that form's file list (`LobbyFindFile` 005cb5df), so no host of a
  network game sends a file on TCP 33335, no client opens one for writing
  (`OpenGameFileWithChecksum` 004b0015), and no 0x3c reports on one. The WON room fetches files
  its own way (`notes/neoee_host.md` 13);
- `-hostgame`'s game (005227e4): its host asks to join its own server, which seats a player only
  by name in a person's block, finds none, as no lobby filled the blocks, and refuses it and
  everyone else with result 3. The port hosts a LAN room of that name instead **[port]**.

**The version string and content checksum** (ee:00537fe5, at start-up) **[sure]**:
the checksum is the 32-bit sum of every byte of `Low-Level Engine.dll`, `sxlrt233.dll`,
`TCP Protocol.dll`, `Data\Db\*.dat`, `Data\Unit AI Scripts\*.tai` and `Data\Models\*.cem`
(ee:00534814, skipping one file whose name is stored encrypted), plus each archive's
`Timestamp` tag. The version string is a base string with `.%04d` of `checksum & 0x1fff`
appended. The base string is `v2.00` (seen on the wire: base 1.13 sends `v2.00.6345`, NeoEE
`v2.00.3750`; `notes/neoee_join.md` 1). So two copies interoperate only with identical
DLLs and data; a port must reproduce both values exactly or patch them.

Checked against copies of the files on 2026-12-25, exactly for both. Only loose files count, since
the directory walk does not see into the archives:

| | base 1.13 | NeoEE |
| --- | --- | --- |
| `Low-Level Engine.dll` | 113,596,756 | 113,596,836 |
| `sxlrt233.dll` | 103,813,779 | 103,813,779 |
| `TCP Protocol.dll` | 1,972,077 | 1,998,130 |
| loose databases (`dbworld`, `dbstartingresources`, `dbuicontrols`, and NeoEE's `dbgamevariant`) | 91,425,599 | 91,577,095 |
| `data.ssa`'s `Timestamp`, 12,780,827, twice | 25,561,654 | 25,561,654 |
| sum | `0x140c98c9` | `0x140f4ea6` |

That the `Timestamp` goes in twice is read from the sums; why (the archive listed twice, say) was
not looked for **[gap]**. `Data\Models\amb_rock.cem` (1,385), which an installation has loose, is
not in them, so it is the file skipped by its encrypted name **[likely]**. A database changed
inside `data.ssa` is not noticed by the original.
The port claims the recorded value of the copy it stands for (`original_won_join`), as host and as
joiner, and refuses any other; it has none of those DLLs or loose files of its own to add up.

**A person whose own files differ is warned and may play [port]**, by decision on 2026-12-25, where
the original would keep that person out:

- **Which files.** Those that decide a game (`world_builder::rule_files`): 23 databases, and every
  civilization, unit AI script, model and random map script. The interface's databases and stray
  copies do not count, neither here nor in the number the LAN screen shows (`fingerprint_shown`).
- **What is known.** `known_files` keeps numbers alone: for each file, the FNV-1a of its name and of
  its name and bytes, from every edition we have had: the archive as it is unpacked, 1.13's
  and NeoEE's loose databases, and the map scripts of the first release, of 1.13 and of NeoEE. One
  name may have several known copies. No copy in another language was at hand **[gap]**.
- **What differs.** A known name with other bytes, or a file of a known name missing (but not a map
  script: the editions have different ones, and the room tells who lacks its map). A file of an
  unknown name says nothing, so a civilization or a map of one's own does not warn.
- **What is said**, once a visit to the LAN screen, as a line of the room's chat on that person's
  screen alone, to a host as the room opens and to a joiner once seated: that some files differ from
  the copies RustEE knows, of which kinds, that a game with others may go out of step, and
  that everybody's data number should be the same. It does not say the files were changed,
  because an edition we have not seen would be told the same.
- **Another edition.** Every LAN room of the port plays as NeoEE: host and joiner both claim its version
  and content (`crates/app/src/won/lan.rs`, `crates/app/src/won/game.rs`). So each can tell
  from its own files, with nothing sent, whether a game with them goes as with NeoEE's, and a person
  whose known copy does not is told that in the same line. Of the copies at hand those are 1.13's
  `dbstartingresources`, whose "Tournament - Defensive" and "Standard - Low" give other amounts, and the
  first release's scripts for medium, huge and gigantic Plains (compared byte for byte, 2026-12-25).
- **Other bytes, the same game.** The archive's `dbworld`, `dbstartingresources` and
  `dbgamevariant`, and 1.13's `dbworld`, differ from NeoEE's only in what the port supplies itself: the
  population limit's range (row 26), the most wonders (row 77), the citizens a room starts its slots
  with (row 48, which the room then sends), and the presets and variants NeoEE adds. Nobody is warned
  of those, though the data numbers of two such people differ **[from the code and the tables; not
  played]**.

## 7. Keepalives, timeouts and disconnects

- **Client silence timeout** (lle:`NESynchronousClient::Receive`) **[sure]**: the receive thread
  waits in 10 s slices. Each slice with no datagram adds 10 s; below 75 s it calls a warning
  hook with the time left; at 75 s, if connected and at least one CT has arrived and the game is
  not in a state that excuses silence, it clears its queue and reports the host lost. Any
  datagram resets the count.
- **Host heartbeats** (lle:`SendCommunicationsTick` 10054ab8) **[sure]**: when the send timer
  fires but the host is not yet tuned to send CTs, it broadcasts `ServerIsAlive` (0x3a), which
  clients discard after it has reset their timer. While pinging is on (`StartPing`,
  lle:1000a81d) and the game is not running, it sends `PlayerConnectionCheck` (0x29) with its
  clock every 3000 ms; clients answer 0x2a.
- **Reliability without sequence numbers** (`NEMessageManager.cpp`, lle:1004f0b5..10050485)
  **[likely]**: a "guaranteed" broadcast is kept per destination slot until a reply for which
  the original's `IsResponse` is true arrives (CT 0x26 ↔ 0x27 with the same CT number, pause
  0x33 ↔ 0x34 with the same id, and so on). Unanswered slots get the message again every
  `+0x1ac` ms, up to `+0x1b0` times; then `BootAllLaggers` (lle:`NESynchronousServer::Main`
  1005581d). Those two values are **[gap]**. `SendToAllAndWait` is called by the game with a
  15000 ms wait (ee:00545b79, the autosave, and two other call sites).
- **Client rate limit** (lle:10052903) **[likely]**: in each 1 s window after a first message,
  at most ten more pass, and only messages whose slot 3 allows it; the rest are dropped.
- **Disconnect** **[sure]**: a leaving client sends `ClientDisconnectionNotification` (0x24,
  `u8` exiting); the host answers nothing (no code builds a 0x25 to send: its sending
  constructor lle:10008b34 has no caller and the game imports none of it) and broadcasts
  `RemovePlayer` (0x2b). A reconnect uses
  0x37 → 0x38 while the host waits for reconnects (`StartWaitingForReconnects`, lle:1000a825;
  20 s window in lle:`NESynchronousServer::Main`). Socket close is plain `closesocket`; UDP
  sends nothing on close **[sure]** (tcp:`NPIMCloseConnection` 10001504).
- **A leave that is lost** **[sure]** (read 2026-12-21). `EEExitGame` (00663432) hands the
  0x24 (is-exiting 1) to the client's `ProcessLocalUserInput` (its vtable's `+0x18`, the import
  thunk 006839e2), which sends it at once (`SendAMessage` lle:10053245, `LagSendLossCallback`
  10052654: one `NEProtocol::Send`) and returns: no queue, no wait, no second send. So when the
  datagram is lost the host sees only a silent client, and removes it as one that lags, 57.6 s
  into a game (`network_messages.md` 4.3), while the others wait. Another way out
  (005c9a0b, `EEUIELECancel::ProcessEvent`, is-exiting 0) takes `ProcessGuaranteedLocalUserInput`
  (`+0x14`), whose messages ride in the next 0x27 and are resent with it. The port's client
  does as the first, and its host as the original's
  (`party_tests::a_leave_that_is_lost_ends_in_the_originals_removal`).
- **Whom a removal does not reach** **[sure for the code; seen live once with NeoEE hosting,
  2026-12-22]**. The vote and the lag boot remove a client as booted
  (`RemovePlayerFromGameInProgress(slot, true, ...)`, lle:1005499e), which calls `UnregisterSlot`
  (1005576e) before it queues the 0x2b for the next tick. Unregistering sends nothing
  (`NPIMResetClientConnection`, tcp:1000292b, only clears the port kept for the slot), and what the
  client sends afterwards comes from an address the host no longer knows and is dropped
  (`NPIMReceiveFrom` 1000264c). So the last thing a client voted out hears is the tick that asks for
  the dump, and nothing tells it that it is out of sync: "You are out-of-synch..." below is for a
  client's own 0x2b, which neither removal can deliver. Its client warns of the silent host as of
  any (`EEClient`'s vtable `+0x58`, 004b1168: 0x779d with the seconds left), loses it (75 s; NeoEE
  25 s) and elects a new one. With two people that is itself, and it plays on alone. With more it may
  elect somebody who still plays in the game it was removed from and never answers; its silence goes
  on counting over the reconnection (lle:10052d3f), loses that one too (004b0b74 tests nothing that
  the first migration changed) **[likely]**, and the next election leaves it out, until it is alone.
  The port's client and host do the same. Until 2026-12-22 its client ended the game when the peer
  it had elected did not answer. Tests: `party_tests::a_joiner_out_of_sync_hears_nothing_and_plays_
  on_alone`, `one_voted_out_of_three_ends_alone_and_the_two_play_on`, and
  `won_loopback::tests::a_joiner_voted_out_of_sync_is_told_nothing` for `cargo lan won-join`, which
  writes the dump too and, being a tool, says what the silence most likely means **[port]**.
- **What a removal says** (`EEServer::OnPlayerDropped` 004c34ad, `EEClient::OnPlayerDropped`
  004b02fc; arguments: the slot, already closed, out of sync, exiting) **[sure]**. Nothing once
  the peer's own game is ending (`+0x34c` on the host, `+0xfb` or `+0xe0` on a client). Another
  player's removal: a chat log line (`AddChatLogEntry` 00661e91) in white under `Language.dll`
  0x7c45 ("--GAME--") for twice `dbworld` row 25's time, 0x7bdc ("Player '%s' is
  out-of-synch...") when out of sync, else 0x7794 ("... has dropped out of the game!"), with the
  player's name, then `PlayerLeft` (00530bf8); the host also unregisters the slot unless it was
  already closed and lowers its player count. The local player's own removal: a message box
  (`ShowLobbyRefusalMessage_0065c6a9`) with 0x7bde ("You are out-of-synch...") or 0x7bdf ("You
  have been booted due to internet lag..."), whose OK posts the game's end (004c36ce, thread
  message 0x412); when exiting, the end without a box. On a client the host's removal (0xfe)
  logs 0x7bdd ("Host '%s' is out-of-synch...") only when out of sync, then marks it lost and
  goes to the migration (vtable `+0x4c`). Unless exiting, everyone plays `sounds\Booted.wav`,
  or `sounds\OutOfSynch.wav` when out of sync. Ported as `crates/app/src/dropped.rs` (the
  strings and the box) with `won::playing` and `triggers::advance_networked` (the notes and the
  sounds); the client now carries the 0x2b's exiting byte (`original_guest::Heard::removed`).

## 8. The lobby and the start of the game

The whole sequence, from the connection request to the first game CT, with every field, is in
`notes/network_messages.md` 6 **[sure unless marked there]**. In short: the 0x23 is a datagram;
the game options (0xa9), the lobby blocks (0x5b) and a 0x23 with result 0 follow inside pre-game
CTs; `StartLoading` (0x5d), the network slots (0x6a), `LoadMainScreen` (0x97) and `StartGame`
(0x2d) ride in CTs too, while the client's answers (0x5e, 0x98) are datagrams. `AddPlayer`
(0x20) is never sent, and a 0x2d inside a CT gets no 0x2e.

---

## For the port

`crates/lockstep` today is the original's protocol shape (host-ordered CTs, client grants,
checksum comparison) with our own wire: kinds 1–3, `u64` checksums, a length prefix on a stream.
Its `wire.rs` and `lib.rs` docs say the original used TCP; it used UDP (section 1). To speak to
the retail game:

1. **Transport at the edge.** UDP on 33334 for game traffic and discovery, TCP 33335 for files,
   in `tools/xtask` (and later `crates/app`), not in the deterministic crate. One message per
   datagram, no length prefix; drop the stream framing.
2. **Cipher in `lockstep`.** Add the 261-byte key table (a `const`, or generated by the ported
   `URandom` from `random_map`), RC4 with the 7-byte slice at `k − 1`, and the key byte in byte
   0. Pure functions over caller buffers, `no_std`, no allocation; the key choice comes from the
   caller so the crate stays deterministic.
3. **Messages.** Replace kinds 1–3 with the original header (key, type, for-slot, from-slot) and
   the engine bodies of section 5: 0x26 instead of "turn", 0x27 instead of "checksum", the
   player's commands as whole game messages (`recorded_games.md` table) inside them instead of
   our `Action` encoding. Strings as `u32 len+2`, bytes, two zeros. Reject unknown types and
   short bodies with `Err`, never by asserting.
4. **Checksum width and algorithm.** The original answers with `u32` fields (0x27, 0x32); ours
   is `u64`, and which field holds the world checksum is a **[gap]** to close before comparing
   with a retail peer.
5. **Handshake and lobby.** Discovery (0x15/0x16), 0x22/0x23 with the result codes, the version
   string and the content checksum computed the original's way, slot assignment, then the lobby
   messages of section 8. Until our game data matches retail byte for byte, interoperability
   needs the version string and checksum taken from the retail install.
6. **Reliability.** Resend unanswered guaranteed messages and pair replies by `IsResponse`
   rules; host-side lag booting; the client's 75 s silence timeout and 10 s/5 s connection
   retries. All timers belong to the edge; the state machines take "time passed" as input.
7. **Slots.** The host assigns `from-slot` itself from the source address; our host must do the
   same rather than trusting a field from the client.
