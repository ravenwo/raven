use super::Call;

unsafe extern "C-unwind" {
    #[link_name = "raven_elements_enter"]
    pub fn enter();
    #[link_name = "raven_elements_forward"]
    fn raven_elements_forward(target: unsafe extern "C" fn(), call: &Call) -> usize;
}

pub unsafe fn forward(target: unsafe extern "C" fn(), call: &Call) -> usize {
    unsafe { raven_elements_forward(target, call) }
}

std::arch::global_asm!(
    ".text",
    ".globl raven_elements_enter",
    ".def raven_elements_enter; .scl 2; .type 32; .endef",
    ".p2align 4",
    ".seh_proc raven_elements_enter",
    "raven_elements_enter:",
    "sub rsp, 0x88",
    ".seh_stackalloc 0x88",
    ".seh_endprologue",
    "mov [rsp + 0x20], rcx",
    "mov [rsp + 0x28], rdx",
    "mov [rsp + 0x30], r8",
    "mov [rsp + 0x38], r9",
    "mov rcx, [rsp + 0xB0]",
    "mov [rsp + 0x40], rcx",
    "mov rcx, [rsp + 0xB8]",
    "mov [rsp + 0x48], rcx",
    "mov rcx, [rsp + 0xC0]",
    "mov [rsp + 0x50], rcx",
    "mov rcx, [rsp + 0xC8]",
    "mov [rsp + 0x58], rcx",
    "movsd qword ptr [rsp + 0x60], xmm0",
    "movsd qword ptr [rsp + 0x68], xmm1",
    "movsd qword ptr [rsp + 0x70], xmm2",
    "movsd qword ptr [rsp + 0x78], xmm3",
    "lea rcx, [rsp + 0x20]",
    "call rax",
    "add rsp, 0x88",
    "ret",
    ".seh_endproc",
    "",
    ".globl raven_elements_forward",
    ".def raven_elements_forward; .scl 2; .type 32; .endef",
    ".p2align 4",
    ".seh_proc raven_elements_forward",
    "raven_elements_forward:",
    "sub rsp, 0x48",
    ".seh_stackalloc 0x48",
    ".seh_endprologue",
    "mov rax, rcx",
    "mov rcx, [rdx + 0x20]",
    "mov [rsp + 0x20], rcx",
    "mov rcx, [rdx + 0x28]",
    "mov [rsp + 0x28], rcx",
    "mov rcx, [rdx + 0x30]",
    "mov [rsp + 0x30], rcx",
    "mov rcx, [rdx + 0x38]",
    "mov [rsp + 0x38], rcx",
    "movsd xmm0, qword ptr [rdx + 0x40]",
    "movsd xmm1, qword ptr [rdx + 0x48]",
    "movsd xmm2, qword ptr [rdx + 0x50]",
    "movsd xmm3, qword ptr [rdx + 0x58]",
    "mov rcx, [rdx]",
    "mov r8, [rdx + 0x10]",
    "mov r9, [rdx + 0x18]",
    "mov rdx, [rdx + 0x08]",
    "call rax",
    "add rsp, 0x48",
    "ret",
    ".seh_endproc",
);
