/* STM32F411CE memory layout for LibreKey.
 *
 * 512 KiB flash:
 *   sectors 0..4 : 128 KiB  firmware code (FLASH below)
 *   sector 5     : 128 KiB  credential store bank 0 (0x0802_0000)
 *   sector 6     : 128 KiB  credential store bank 1 (0x0804_0000)
 *   sector 7     : 128 KiB  hot metadata region     (0x0806_0000)
 *
 * The last 384 KiB is intentionally NOT part of the code FLASH region.
 */
MEMORY
{
	FLASH : ORIGIN = 0x08000000, LENGTH = @CODE_LENGTH@
	RAM   : ORIGIN = 0x20000000, LENGTH = @RAM_LENGTH@
}

REGION_ALIAS("REGION_TEXT", FLASH);
REGION_ALIAS("REGION_RODATA", FLASH);
REGION_ALIAS("REGION_DATA", RAM);
REGION_ALIAS("REGION_BSS", RAM);
REGION_ALIAS("REGION_HEAP", RAM);
REGION_ALIAS("REGION_STACK", RAM);