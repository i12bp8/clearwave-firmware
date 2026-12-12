/* SPDX-License-Identifier: Apache-2.0
 * ClearWave native memory layout for the PY32F071 UV-K5 V3 family.
 * The factory bootloader occupies 0x08000000-0x080027FF and is never linked over. */
MEMORY
{
  FLASH (rx)  : ORIGIN = 0x08002800, LENGTH = 118K
  /* The first 4 KiB of RAM is the installed-app code window (core::app::CODE_BASE).
   * Apps are linked to run there; the firmware never places anything in it. */
  APPCODE (rwx) : ORIGIN = 0x20000000, LENGTH = 4K
  RAM   (rwx) : ORIGIN = 0x20001000, LENGTH = 12K
}

ENTRY(cw_reset);
_stack_top = ORIGIN(RAM) + LENGTH(RAM);

SECTIONS
{
  .vector_table ORIGIN(FLASH) :
  {
    LONG(_stack_top);
    KEEP(*(.vector_table.handlers));
  } > FLASH

  .text : { *(.text .text.*); } > FLASH
  .rodata : ALIGN(4) { *(.rodata .rodata.*); . = ALIGN(4); } > FLASH

  .data : ALIGN(4)
  {
    _sdata = .;
    *(.data .data.*);
    . = ALIGN(4);
    _edata = .;
  } > RAM AT > FLASH
  _sidata = LOADADDR(.data);

  .bss (NOLOAD) : ALIGN(4)
  {
    _sbss = .;
    *(.bss .bss.*);
    . = ALIGN(4);
    _ebss = .;
  } > RAM

  /* Keep at least 2 KiB between the statics and the top of RAM for the stack. */
  ASSERT(_ebss + 2048 <= _stack_top, "ClearWave statics leave less than 2 KiB of stack")

  /DISCARD/ : { *(.ARM.exidx .ARM.exidx.* .ARM.extab.*); }
}
