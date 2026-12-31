# MSX1: hardware facts

Tags: `[H]` published documentation (the MSX Technical Data Book, the AY-3-8910, 8255 and TMS9918A data sheets, published notes on the cartridge
chips), `[O]` observed in blueMSX run as a black box, `[H?]` not settled. The TMS9918A's own facts (T1-T9) are in `machines/sega/docs/sms-facts.md`.

| Fact | What | Source |
|---|---|---|
| CP1 | The Z80 runs at 3.579545 MHz with one wait clock in every opcode fetch; 228 clocks a line, 262 or 313 lines. | [H] |
| BI1 | Bit 7 of the BIOS's byte `$002B` is set on a 50 Hz machine: `--tv auto` follows it. | [H] |
| KB1 | The keyboard is 11 rows of 8 keys, chosen by port C bits 0-3 and read low on port B. The order is the international machine's. | [H]; every key typed into BASIC |
| JS1 | Joysticks on the PSG's port A: up, down, left, right, trigger 1, trigger 2 on bits 0-5, low when held; port B bit 6 picks the socket. | [H] |
| TP1 | A `.cas` file is a row of blocks, each behind `1F A6 DE BA CC 13 7D 74` at a multiple of eight, which stands for the leading tone. | [H] |
| TP2 | 1200 baud: a 0 is one cycle of 1200 Hz, a 1 two of 2400 Hz; a byte has a start bit 0, its bits from the lowest, two stop bits 1. | [H]; the BIOS loads it |
| TP3 | The leading tone is 16000 cycles of 2400 Hz before a file's name and 4000 before its data. | [H] |
| TP4 | A block of ten equal type bytes (`D0`, `D3`, `EA`) and six characters is a file's name. | [H] |
| TP5 | The tape moves while port C bit 4 is low (the motor relay); its signal is bit 7 of the PSG's port A. | [H] |
| CA1 | A cartridge without a bank chip begins at `$4000`, or at `$8000` when its header points there, or at 0 when it is larger than 32 KB. | [H] |
| CA2 | Konami: 8 KB banks, the first fixed at `$4000`; registers at `$6000`, `$8000`, `$A000`. | [H] |
| CA3 | Konami with the SCC: registers at `$5000`, `$7000`, `$9000`, `$B000`; bank `$3F` at `$9000` shows the SCC at `$9800`. | [H] |
| CA4 | ASCII 8 KB: registers at `$6000`, `$6800`, `$7000`, `$7800`. | [H] |
| CA5 | ASCII 16 KB: registers at `$6000` and `$7000`. Which chip a large file wants is guessed from the addresses it stores to; `--mapper` names it. | [H]; no game at hand to check |
| SC1 | The SCC has five channels playing waves of 32 signed bytes; channels 4 and 5 share the fourth wave. | [H] |
| SC2 | Waves at `$00-$7F`, periods at `$80`, volumes at `$8A`, channel switches at `$8F`; the registers cannot be read. | [H] |
| SC3 | A channel steps every period + 1 clocks. | [H] |
| SC4 | It stands still with a period below 9. | [H] |
| SC5 | Volumes are linear, 0 to 15. | [H] |

## Checked against blueMSX

`check.rom` (`machines/coleco/scenarios/check.asm`): no pixel of 49152 differs; the first two tones are 440.2 and 261.5 Hz here, 440.1 and 261.1 Hz there.

## Open

- No game was at hand: the bank chips and the SCC have unit tests only.
- No disk drive, no MSX2, no recording to tape. The national keyboards other than the international one are not declared.
