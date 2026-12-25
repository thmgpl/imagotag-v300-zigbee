/* EFR32FG22C121F256GM40: 256 KB flash (strony po 8 KB), 32 KB RAM.
 * Pierwsza strona to program startowy (folder bootloader). Granice musza sie
 * zgadzac z tag-core/src/update.rs.
 * Ostatnie 16 KB to klucze i licznik ramek sieci Zigbee; ten zakres musi
 * sie zgadzac z src/storage.rs.
 */
MEMORY
{
    FLASH       : ORIGIN = 0x00002000, LENGTH = 232K
    PERSISTENCE : ORIGIN = 0x0003C000, LENGTH = 16K
    RAM         : ORIGIN = 0x20000000, LENGTH = 32K
}

ASSERT(ORIGIN(FLASH) + LENGTH(FLASH) == ORIGIN(PERSISTENCE),
  "Program musi konczyc sie przed obszarem kluczy");
/* Pod tym adresem zaczyna sie RAM programu startowego. */
ASSERT(_stack_end <= 0x20005000,
  "Blok diagnostyczny wchodzi na RAM programu startowego");
ASSERT(ORIGIN(PERSISTENCE) + LENGTH(PERSISTENCE) == 256K,
  "Klucze musza zajmowac koniec pamieci 256 KB");
/* Autor stosu zmierzyl zuzycie 11,2 KB i wymaga zapasu do 14 KB. */
ASSERT(_stack_start - _stack_end >= 14K,
  "Za malo miejsca na stos: zmniejsz statyczny RAM");
