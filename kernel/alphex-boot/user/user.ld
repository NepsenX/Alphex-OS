ENTRY(_start)

SECTIONS
{
    . = 0x200000;

    .text : ALIGN(4K)
    {
        KEEP(*(.text._start))
        *(.text*)
    }

    .rodata : ALIGN(4K)
    {
        *(.rodata*)
        *(.data.rel.ro*)
    }

    .data : ALIGN(4K)
    {
        *(.data*)
        *(.got*)
    }

    .bss (NOLOAD) : ALIGN(4K)
    {
        *(COMMON)
        *(.bss*)
    }

    /DISCARD/ :
    {
        *(.comment*)
        *(.note*)
        *(.eh_frame*)
        *(.gnu.hash*)
        *(.hash*)
    }
}
