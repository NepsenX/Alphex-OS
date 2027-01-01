ENTRY(_start)

SECTIONS
{
    . = 1M;

    .text : ALIGN(4K)
    {
        KEEP(*(.multiboot))
        *(.text*)
    }

    .rodata : ALIGN(4K)
    {
        *(.rodata*)
    }

    .data : ALIGN(4K)
    {
        *(.data*)
    }

    . = ALIGN(4K);
    __bss_start = .;
    .bss :
    {
        *(COMMON)
        *(.bss*)
    }
    . = ALIGN(4K);
    __bss_end = .;

    /* M4 user-mode pages: mapped by PD[1] (2 MiB..4 MiB) with U/S=1.
       Keep code (RX) and stack (RW, NOLOAD) in separate segments so the
       ELF remains W^X and the pages are 4 KiB separated. */
    . = ALIGN(2M);
    .utext : ALIGN(4K)
    {
        KEEP(*(.utext))
    }
    . = ALIGN(4K);
    __ubss_start = .;
    .ubss (NOLOAD) :
    {
        KEEP(*(.ubss))
    }
    . = ALIGN(4K);
    __ubss_end = .;
}
