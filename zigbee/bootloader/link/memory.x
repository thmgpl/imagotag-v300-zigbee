/* Program startowy: pierwsza strona pamieci procesora. RAM zaczyna sie za
 * blokiem diagnostycznym programu etykiety, zeby licznik startow i ostatni
 * blad przetrwaly reset.
 */
MEMORY
{
    FLASH : ORIGIN = 0x00000000, LENGTH = 8K
    RAM   : ORIGIN = 0x20005000, LENGTH = 12K
}

ASSERT(_stack_start - _stack_end >= 2K, "Za malo miejsca na stos");
