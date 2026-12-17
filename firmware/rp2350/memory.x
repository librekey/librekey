/* RP2350 (Raspberry Pi Pico 2, 4 MiB QSPI flash, 520 KiB SRAM) memory layout
 * for LibreKey.
 *
 *   flash offsets:
 *   0x0000_0000 .. 0x003F_AFFF   IMAGE_DEF + FLASH  firmware code (4 MiB - 20 KiB)
 *   0x003F_B000 .. 0x003F_BFFF   credential store bank 0 (4 KiB sector)
 *   0x003F_C000 .. 0x003F_CFFF   credential store bank 1 (4 KiB sector)
 *   0x003F_D000 .. 0x003F_DFFF   hot metadata region     (4 KiB sector)
 *   0x003F_E000 .. 0x003F_EFFF   large-blob bank 0       (4 KiB sector)
 *   0x003F_F000 .. 0x003F_FFFF   large-blob bank 1       (4 KiB sector)
 *
 * The last 20 KiB is intentionally NOT part of the code FLASH region.
 * The RP2350 bootrom expects the IMAGE_DEF `.start_block` at the start of the
 * XIP window, so it is placed first in FLASH ahead of the vector table.
 */
MEMORY
{
	BOOT  : ORIGIN = 0x10000000, LENGTH = 0x200
	FLASH : ORIGIN = 0x10000200, LENGTH = 4096K - 20K - 0x200
	RAM   : ORIGIN = 0x20000000, LENGTH = 520K
}

SECTIONS
{
	.start_block : ALIGN(4)
	{
		KEEP(*(.start_block));
	} > BOOT
}
