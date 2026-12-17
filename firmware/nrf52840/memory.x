/* nRF52840 memory layout for LibreKey.
 *
 * Flash starts at 0x00000000 (1 MiB). The last 20 KiB
 * (0x000FB000 .. 0x000FFFFF, STORE_BYTES in librekey-nrf52840) is reserved
 * for the credential store (five 4 KiB NVMC sectors) and is intentionally
 * NOT part of the code FLASH region. RAM is the full 256 KiB SRAM.
 */
MEMORY
{
  FLASH : ORIGIN = 0x00000000, LENGTH = 1028096
  RAM   : ORIGIN = 0x20000000, LENGTH = 256K
}