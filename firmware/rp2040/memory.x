/* RP2040 (Raspberry Pi Pico, 2 MiB QSPI flash) memory layout for LibreKey.
 *
 *   flash offsets:
 *   0x0000_0000 .. 0x0000_00FF   BOOT2  256-byte second-stage boot loader
 *   0x0000_0100 .. 0x001F_AFFF   FLASH  firmware code (2048K - 256 - 20K)
 *   0x001F_B000 .. 0x001F_BFFF   credential store bank 0 (4 KiB sector)
 *   0x001F_C000 .. 0x001F_CFFF   credential store bank 1 (4 KiB sector)
 *   0x001F_D000 .. 0x001F_DFFF   hot metadata region     (4 KiB sector)
 *   0x001F_E000 .. 0x001F_EFFF   large-blob bank 0       (4 KiB sector)
 *   0x001F_F000 .. 0x001F_FFFF   large-blob bank 1       (4 KiB sector)
 *
 * The last 20 KiB is intentionally NOT part of the code FLASH region.
 */
MEMORY
{
	BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
	FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100 - 20K
	RAM   : ORIGIN = 0x20000000, LENGTH = 264K
}