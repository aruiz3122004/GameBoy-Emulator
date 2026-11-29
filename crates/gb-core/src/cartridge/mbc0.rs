//! Mapper MBC0 (ROM directa de 32 KiB sin conmutación de bancos).

/// Estado del cartucho sin mapper (solo lectura directa en `0x0000..=0x7FFF`).
#[derive(Debug, Clone, Default)]
pub struct Mbc0;
