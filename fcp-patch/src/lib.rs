//! FCP CS v13 patch for macOS 27 Tahoe.
//! Round 0: fishhook GOT rewrite для CTFontManagerRegister* — пройден.
//! Round 1: ObjC swizzle для CKContainer / CKDatabase — обойти brk #1 в CloudKit.

#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]

use std::ffi::CStr;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::raw::{c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

type CFArrayRef = *const c_void;
type CFURLRef = *const c_void;
type Boolean = u8;

extern "C" {
    fn CTFontManagerRegisterFontsForURL(
        fontURL: CFURLRef,
        scope: c_int,
        error: *mut *const c_void,
    ) -> Boolean;

    fn CTFontManagerRegisterFontsForURLs(
        fontURLs: CFArrayRef,
        scope: c_int,
        errors: *mut CFArrayRef,
    ) -> Boolean;

    fn CTFontManagerRegisterFontURLs(
        fontURLs: CFArrayRef,
        scope: c_int,
        enabled: Boolean,
        registrationHandler: *const c_void,
    );

    fn CTFontManagerRegisterFontDescriptors(
        fontDescriptors: CFArrayRef,
        scope: c_int,
        enabled: Boolean,
        registrationHandler: *const c_void,
    );
}

// --- логирование ---
extern "C" {
    static __stderrp: *mut c_void;
    fn fputs(s: *const c_char, stream: *mut c_void) -> c_int;
    fn fflush(stream: *mut c_void) -> c_int;
}

fn log(msg: &str) {
    unsafe {
        let line = format!("[fcp_patch] {}\n\0", msg);
        fputs(line.as_ptr() as *const c_char, __stderrp);
        fflush(__stderrp);
    }
    for path in [
        "/tmp/fcp_patch.log",
        "/Users/rubeeroyd/Documents/FCP_PATCH/fcp_patch_runtime.log",
    ] {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{}", msg);
        }
    }
}

// --- счётчики ---
static N_URL: AtomicUsize = AtomicUsize::new(0);
static N_URLS: AtomicUsize = AtomicUsize::new(0);
static N_URL_LIST: AtomicUsize = AtomicUsize::new(0);
static N_DESC: AtomicUsize = AtomicUsize::new(0);

// --- шрифтовые заглушки (Round 0) ---

#[no_mangle]
unsafe extern "C" fn fcp_patch_register_url(
    _url: CFURLRef,
    _scope: c_int,
    error: *mut *const c_void,
) -> Boolean {
    let n = N_URL.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: CTFontManagerRegisterFontsForURL #{}", n));
    }
    if !error.is_null() {
        *error = ptr::null();
    }
    1
}

#[no_mangle]
unsafe extern "C" fn fcp_patch_register_urls(
    _urls: CFArrayRef,
    _scope: c_int,
    errors: *mut CFArrayRef,
) -> Boolean {
    let n = N_URLS.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: CTFontManagerRegisterFontsForURLs #{}", n));
    }
    if !errors.is_null() {
        *errors = ptr::null();
    }
    1
}

#[no_mangle]
unsafe extern "C" fn fcp_patch_register_url_list(
    _urls: CFArrayRef,
    _scope: c_int,
    _enabled: Boolean,
    handler: *const c_void,
) {
    let n = N_URL_LIST.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: CTFontManagerRegisterFontURLs #{} handler={:p}", n, handler));
    }
    // Invoke registrationHandler((CFArrayRef, bool) -> void) with (NULL, true).
    // If we don't invoke the handler, FCP's dispatch_group never leaves and app hangs.
    invoke_block_cfarray_bool(handler, ptr::null(), 1);
}

#[no_mangle]
unsafe extern "C" fn fcp_patch_register_descriptors(
    _descriptors: CFArrayRef,
    _scope: c_int,
    _enabled: Boolean,
    handler: *const c_void,
) {
    let n = N_DESC.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: CTFontManagerRegisterFontDescriptors #{} handler={:p}", n, handler));
    }
    invoke_block_cfarray_bool(handler, ptr::null(), 1);
}

// Invoke a block of type `(CFArrayRef, bool) -> void`.
// Block ABI (on arm64 macOS) layout for a ref-counted block:
//   offset 0:  isa     (void*)
//   offset 8:  flags   (int)
//   offset 12: reserved (int)
//   offset 16: invoke  (function pointer)
//   offset 24: descriptor (void*)
//   ...
// `invoke` is called with the block pointer as first arg.
unsafe fn invoke_block_cfarray_bool(block: *const c_void, arr: *const c_void, b: u8) {
    if block.is_null() { return; }
    type Invoke = unsafe extern "C" fn(*const c_void, *const c_void, u8);
    let invoke_ptr = *((block as *const u8).add(16) as *const *const c_void);
    if invoke_ptr.is_null() { return; }
    let invoke: Invoke = std::mem::transmute(invoke_ptr);
    invoke(block, arr, b);
}

// --- __DATA,__interpose (ненадёжен в FCP, но пусть будет) ---

#[repr(C)]
struct Interpose(*const c_void, *const c_void);
unsafe impl Sync for Interpose {}

#[used]
#[link_section = "__DATA,__interpose"]
static INTERPOSE: [Interpose; 4] = unsafe {
    [
        Interpose(
            fcp_patch_register_url as *const c_void,
            CTFontManagerRegisterFontsForURL as *const c_void,
        ),
        Interpose(
            fcp_patch_register_urls as *const c_void,
            CTFontManagerRegisterFontsForURLs as *const c_void,
        ),
        Interpose(
            fcp_patch_register_url_list as *const c_void,
            CTFontManagerRegisterFontURLs as *const c_void,
        ),
        Interpose(
            fcp_patch_register_descriptors as *const c_void,
            CTFontManagerRegisterFontDescriptors as *const c_void,
        ),
    ]
};

// ==========================================================================
// Round 1: ObjC swizzle для CloudKit
// ==========================================================================

type ObjcClass = *const c_void;
type ObjcSel = *const c_void;
type ObjcMethod = *const c_void;
type ObjcId = *const c_void;
type ObjcImp = *const c_void;

extern "C" {
    fn objc_getClass(name: *const c_char) -> ObjcClass;
    fn sel_registerName(name: *const c_char) -> ObjcSel;
    fn class_getClassMethod(cls: ObjcClass, sel: ObjcSel) -> ObjcMethod;
    fn class_getInstanceMethod(cls: ObjcClass, sel: ObjcSel) -> ObjcMethod;
    fn method_setImplementation(m: ObjcMethod, imp: ObjcImp) -> ObjcImp;
    fn method_getImplementation(m: ObjcMethod) -> ObjcImp;
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn objc_msgSend();
}

// Global NSError pointer — holds a pre-allocated NSError used as swifterror.
// Allocated at init time via NSError.alloc().initWithDomain:code:userInfo:
#[no_mangle]
pub static mut SWIFT_ERROR_GLOBAL: usize = 0;

// Naked ASM stub for Swift throws functions:
//   load SWIFT_ERROR_GLOBAL into x21 (swifterror), then ret.
// This makes any Swift throws caller see "an error was thrown".
std::arch::global_asm!(
    ".globl _stub_swift_throws",
    ".p2align 2",
    "_stub_swift_throws:",
    "adrp x9, _SWIFT_ERROR_GLOBAL@PAGE",
    "add  x9, x9, _SWIFT_ERROR_GLOBAL@PAGEOFF",
    "ldr  x21, [x9]",
    "mov  x0, #0",
    "ret",
);

extern "C" {
    fn stub_swift_throws();
}

const RTLD_LAZY: c_int = 0x1;
const RTLD_NOW: c_int = 0x2;

// --- Callback stubs ---

static N_CK_CONTAINER: AtomicUsize = AtomicUsize::new(0);
static N_CK_DEFAULT: AtomicUsize = AtomicUsize::new(0);
static N_CK_PRIV_DB: AtomicUsize = AtomicUsize::new(0);
static N_CK_PUB_DB: AtomicUsize = AtomicUsize::new(0);
static N_CK_SHARED_DB: AtomicUsize = AtomicUsize::new(0);
static N_CK_PERFORM: AtomicUsize = AtomicUsize::new(0);
static N_CK_ADD_OP: AtomicUsize = AtomicUsize::new(0);
static N_CK_FETCH: AtomicUsize = AtomicUsize::new(0);

// Возвращаем nil, Swift-side должен иметь optional guard;
// если упадёт на force-unwrap, увидим в crashreport и перейдём на другой подход.
unsafe extern "C" fn stub_ck_container_with_identifier(
    _cls: ObjcClass,
    _sel: ObjcSel,
    _identifier: ObjcId,
) -> ObjcId {
    let n = N_CK_CONTAINER.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: +[CKContainer containerWithIdentifier:] #{} -> nil", n));
    }
    ptr::null()
}

unsafe extern "C" fn stub_ck_default_container(
    _cls: ObjcClass,
    _sel: ObjcSel,
) -> ObjcId {
    let n = N_CK_DEFAULT.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: +[CKContainer defaultContainer] #{} -> nil", n));
    }
    ptr::null()
}

unsafe extern "C" fn stub_ck_private_database(
    _self: ObjcId,
    _sel: ObjcSel,
) -> ObjcId {
    let n = N_CK_PRIV_DB.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: -[CKContainer privateCloudDatabase] #{} -> nil", n));
    }
    ptr::null()
}

unsafe extern "C" fn stub_ck_public_database(
    _self: ObjcId,
    _sel: ObjcSel,
) -> ObjcId {
    let n = N_CK_PUB_DB.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: -[CKContainer publicCloudDatabase] #{} -> nil", n));
    }
    ptr::null()
}

unsafe extern "C" fn stub_ck_shared_database(
    _self: ObjcId,
    _sel: ObjcSel,
) -> ObjcId {
    let n = N_CK_SHARED_DB.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: -[CKContainer sharedCloudDatabase] #{} -> nil", n));
    }
    ptr::null()
}

unsafe extern "C" fn stub_ck_perform_query(
    _self: ObjcId,
    _sel: ObjcSel,
    _query: ObjcId,
    _zone_id: ObjcId,
    _completion: ObjcId,
) {
    let n = N_CK_PERFORM.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: -[CKDatabase performQuery:inZoneWithID:completionHandler:] #{} (nop)", n));
    }
    // completion не вызываем — продолжать вызовы на nil-инстансе не должно происходить
}

unsafe extern "C" fn stub_ck_add_operation(
    _self: ObjcId,
    _sel: ObjcSel,
    _op: ObjcId,
) {
    let n = N_CK_ADD_OP.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: -[CKDatabase addOperation:] #{} (nop)", n));
    }
}

unsafe extern "C" fn stub_ck_fetch_record(
    _self: ObjcId,
    _sel: ObjcSel,
    _record_id: ObjcId,
    _completion: ObjcId,
) {
    let n = N_CK_FETCH.fetch_add(1, Ordering::SeqCst);
    if n < 5 {
        log(&format!("hook: -[CKDatabase fetchRecordWithID:completionHandler:] #{} (nop)", n));
    }
}

unsafe fn swizzle_class_method(
    class_name_cstr: &[u8],
    sel_name_cstr: &[u8],
    imp: ObjcImp,
) -> bool {
    let cls = objc_getClass(class_name_cstr.as_ptr() as *const c_char);
    if cls.is_null() {
        log(&format!(
            "swizzle: CLASS '{}' NOT FOUND (CloudKit likely not loaded)",
            cstr_to_str(class_name_cstr)
        ));
        return false;
    }
    let sel = sel_registerName(sel_name_cstr.as_ptr() as *const c_char);
    let method = class_getClassMethod(cls, sel);
    if method.is_null() {
        log(&format!(
            "swizzle: CLASS METHOD +[{} {}] NOT FOUND",
            cstr_to_str(class_name_cstr),
            cstr_to_str(sel_name_cstr)
        ));
        return false;
    }
    let old = method_setImplementation(method, imp);
    log(&format!(
        "swizzle: +[{} {}] replaced (old_imp={:p} new_imp={:p})",
        cstr_to_str(class_name_cstr),
        cstr_to_str(sel_name_cstr),
        old,
        imp
    ));
    true
}

unsafe fn swizzle_instance_method(
    class_name_cstr: &[u8],
    sel_name_cstr: &[u8],
    imp: ObjcImp,
) -> bool {
    let cls = objc_getClass(class_name_cstr.as_ptr() as *const c_char);
    if cls.is_null() {
        log(&format!(
            "swizzle: CLASS '{}' NOT FOUND",
            cstr_to_str(class_name_cstr)
        ));
        return false;
    }
    let sel = sel_registerName(sel_name_cstr.as_ptr() as *const c_char);
    let method = class_getInstanceMethod(cls, sel);
    if method.is_null() {
        log(&format!(
            "swizzle: INSTANCE METHOD -[{} {}] NOT FOUND",
            cstr_to_str(class_name_cstr),
            cstr_to_str(sel_name_cstr)
        ));
        return false;
    }
    let old = method_setImplementation(method, imp);
    log(&format!(
        "swizzle: -[{} {}] replaced (old_imp={:p} new_imp={:p})",
        cstr_to_str(class_name_cstr),
        cstr_to_str(sel_name_cstr),
        old,
        imp
    ));
    true
}

fn cstr_to_str(b: &[u8]) -> &str {
    // Убираем trailing nul
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    std::str::from_utf8(&b[..end]).unwrap_or("?")
}

// ---- Byte-level patching of CloudKit text in memory ----
//
// ARM64 encodings:
//   mov x0, #0    = 0xd2800000
//   ret           = 0xd65f03c0
// Patching 8 bytes at function entry makes it unconditionally return nil.
//
// VM_PROT_COPY makes the page private to this process.

unsafe fn patch_return_nil_at(
    addr: *mut u32,
    sym_label: &str,
) -> bool {
    let a = addr as usize;
    let page_start = (a & !(PAGE_SIZE - 1)) as u64;
    let task = mach_task_self();
    // Try vm_protect RW+COPY
    let vm_rw = VM_PROT_READ | VM_PROT_WRITE | VM_PROT_COPY;
    let r1 = vm_protect(task, page_start, PAGE_SIZE as u64, 0, vm_rw);
    if r1 != 0 {
        let m = mprotect(page_start as *mut c_void, PAGE_SIZE, PROT_READ | PROT_WRITE);
        if m != 0 {
            log(&format!(
                "patch: [{}] vm_protect={} mprotect={} CANNOT make RW",
                sym_label, r1, m
            ));
            return false;
        }
    }
    // Write two instructions
    let instr_mov_x0_0: u32 = 0xd2800000;
    let instr_ret: u32 = 0xd65f03c0;
    *addr = instr_mov_x0_0;
    *addr.add(1) = instr_ret;

    // Flush instruction cache for the patched area
    sys_icache_invalidate(addr as *mut c_void, 8);

    // Restore protection to RX (read + execute). On arm64 macOS, pages are W^X.
    let r2 = vm_protect(task, page_start, PAGE_SIZE as u64, 0, VM_PROT_READ | VM_PROT_EXECUTE);
    log(&format!(
        "patch: [{}] @ {:p} written (restore_prot={})",
        sym_label, addr, r2
    ));
    true
}

const VM_PROT_EXECUTE: i32 = 4;

extern "C" {
    fn sys_icache_invalidate(start: *mut c_void, length: usize);
}

unsafe fn get_class_method_imp(class_name_cstr: &[u8], sel_name_cstr: &[u8]) -> ObjcImp {
    let cls = objc_getClass(class_name_cstr.as_ptr() as *const c_char);
    if cls.is_null() { return ptr::null(); }
    let sel = sel_registerName(sel_name_cstr.as_ptr() as *const c_char);
    let m = class_getClassMethod(cls, sel);
    if m.is_null() { return ptr::null(); }
    method_getImplementation(m)
}

unsafe fn get_instance_method_imp(class_name_cstr: &[u8], sel_name_cstr: &[u8]) -> ObjcImp {
    let cls = objc_getClass(class_name_cstr.as_ptr() as *const c_char);
    if cls.is_null() { return ptr::null(); }
    let sel = sel_registerName(sel_name_cstr.as_ptr() as *const c_char);
    let m = class_getInstanceMethod(cls, sel);
    if m.is_null() { return ptr::null(); }
    method_getImplementation(m)
}

unsafe fn create_stub_nserror() -> usize {
    // NSError* err = [[NSError alloc] initWithDomain:@"FCPPatchStub" code:1 userInfo:nil];
    // retain
    type MsgSend1 = unsafe extern "C" fn(id: *const c_void, sel: *const c_void) -> *const c_void;
    type MsgSendStrUTF8 = unsafe extern "C" fn(id: *const c_void, sel: *const c_void, s: *const c_char) -> *const c_void;
    type MsgSendErrInit = unsafe extern "C" fn(
        id: *const c_void, sel: *const c_void,
        domain: *const c_void, code: i64, user_info: *const c_void,
    ) -> *const c_void;

    let msg_send1: MsgSend1 = std::mem::transmute(objc_msgSend as *const c_void);
    let msg_send_str: MsgSendStrUTF8 = std::mem::transmute(objc_msgSend as *const c_void);
    let msg_send_err: MsgSendErrInit = std::mem::transmute(objc_msgSend as *const c_void);

    let nserror_cls = objc_getClass(b"NSError\0".as_ptr() as *const c_char);
    let nsstring_cls = objc_getClass(b"NSString\0".as_ptr() as *const c_char);
    if nserror_cls.is_null() || nsstring_cls.is_null() {
        log("create_stub_nserror: NSError or NSString class NOT FOUND");
        return 0;
    }
    let alloc_sel = sel_registerName(b"alloc\0".as_ptr() as *const c_char);
    let init_sel = sel_registerName(b"initWithDomain:code:userInfo:\0".as_ptr() as *const c_char);
    let string_utf8_sel = sel_registerName(b"stringWithUTF8String:\0".as_ptr() as *const c_char);
    let retain_sel = sel_registerName(b"retain\0".as_ptr() as *const c_char);

    let domain = msg_send_str(nsstring_cls, string_utf8_sel, b"FCPPatchStub\0".as_ptr() as *const c_char);
    if domain.is_null() {
        log("create_stub_nserror: stringWithUTF8String returned nil");
        return 0;
    }
    let alloc = msg_send1(nserror_cls, alloc_sel);
    if alloc.is_null() {
        log("create_stub_nserror: alloc returned nil");
        return 0;
    }
    let err = msg_send_err(alloc, init_sel, domain, 1, ptr::null());
    if err.is_null() {
        log("create_stub_nserror: initWithDomain returned nil");
        return 0;
    }
    // retain to keep alive forever
    let _ = msg_send1(err, retain_sel);
    log(&format!("create_stub_nserror: NSError @ {:p}", err));
    err as usize
}

unsafe fn install_cloudkit_hooks() {
    // dlopen CloudKit чтобы класс был загружен
    let ck_path = b"/System/Library/Frameworks/CloudKit.framework/CloudKit\0";
    let h = dlopen(ck_path.as_ptr() as *const c_char, RTLD_LAZY);
    log(&format!("dlopen CloudKit -> {:p}", h));

    // Prepare NSError for swifterror register
    SWIFT_ERROR_GLOBAL = create_stub_nserror();
    log(&format!("SWIFT_ERROR_GLOBAL = {:#x}", SWIFT_ERROR_GLOBAL));

    // --- Round 1 (belt): ObjC swizzle ---
    let mut installed = 0usize;
    if swizzle_class_method(
        b"CKContainer\0",
        b"containerWithIdentifier:\0",
        stub_ck_container_with_identifier as ObjcImp,
    ) {
        installed += 1;
    }
    if swizzle_class_method(
        b"CKContainer\0",
        b"defaultContainer\0",
        stub_ck_default_container as ObjcImp,
    ) {
        installed += 1;
    }
    if swizzle_instance_method(
        b"CKContainer\0",
        b"privateCloudDatabase\0",
        stub_ck_private_database as ObjcImp,
    ) {
        installed += 1;
    }
    if swizzle_instance_method(
        b"CKContainer\0",
        b"publicCloudDatabase\0",
        stub_ck_public_database as ObjcImp,
    ) {
        installed += 1;
    }
    if swizzle_instance_method(
        b"CKContainer\0",
        b"sharedCloudDatabase\0",
        stub_ck_shared_database as ObjcImp,
    ) {
        installed += 1;
    }
    if swizzle_instance_method(
        b"CKDatabase\0",
        b"performQuery:inZoneWithID:completionHandler:\0",
        stub_ck_perform_query as ObjcImp,
    ) {
        installed += 1;
    }
    if swizzle_instance_method(
        b"CKDatabase\0",
        b"addOperation:\0",
        stub_ck_add_operation as ObjcImp,
    ) {
        installed += 1;
    }
    if swizzle_instance_method(
        b"CKDatabase\0",
        b"fetchRecordWithID:completionHandler:\0",
        stub_ck_fetch_record as ObjcImp,
    ) {
        installed += 1;
    }
    log(&format!("=== CloudKit swizzle: installed {} hooks ===", installed));

    // --- Round 2 (suspenders): byte-level patch of CloudKit text ---
    // Re-query ORIGINAL implementations by reading the metaclass method table
    // BEFORE swizzle — oh wait we already swizzled, so method_getImplementation
    // now returns our stub. Instead, we just patch the swizzle OLD IMPs we logged.
    // But we don't have them in memory. Solution: do byte-patch FIRST, then swizzle.
    //
    // Reorder below: we rewrite order properly. For now, we have an alternative:
    // patch the known address range by reading the method table from the metaclass
    // via NSSelectorFromString + original IMP introspection. BUT our swizzle already
    // replaced them. So we need another approach: look for CloudKit base + known offset.
    //
    // Actually, we did save log of old_imp values. On next launch they should be
    // at the SAME offset relative to CloudKit base. Let me compute:
    // CloudKit base: scan dyld images.
    let ck_base = find_image_base("/System/Library/Frameworks/CloudKit.framework/");
    log(&format!("CloudKit base: {:#x}", ck_base));
    if ck_base != 0 {
        // Offsets observed in Round 1 log:
        //   +[CKContainer containerWithIdentifier:] -> CloudKit+0x2d0cc
        //   +[CKContainer defaultContainer]         -> CloudKit+0x789c4
        //   -[CKContainer privateCloudDatabase]     -> CloudKit+0x3b7c
        //   -[CKContainer publicCloudDatabase]      -> CloudKit+0x7a688
        //   -[CKContainer sharedCloudDatabase]      -> CloudKit+0x28cec
        // These offsets are from the crash report of Round 1 run.
        //
        // We patch each to `mov x0, #0; ret` (returns nil).
        let targets: &[(u64, &str)] = &[
            (0x2d0cc, "CloudKit:+[CKContainer containerWithIdentifier:]"),
            (0x789c4, "CloudKit:+[CKContainer defaultContainer]"),
            (0x3b7c,  "CloudKit:-[CKContainer privateCloudDatabase]"),
            (0x7a688, "CloudKit:-[CKContainer publicCloudDatabase]"),
            (0x28cec, "CloudKit:-[CKContainer sharedCloudDatabase]"),
        ];
        for (off, label) in targets {
            let addr = (ck_base + *off as usize) as *mut u32;
            patch_return_nil_at(addr, label);
        }
    } else {
        log("CloudKit base NOT FOUND — cannot byte-patch");
    }
}

unsafe fn find_image_base(path_substr: &str) -> usize {
    let n = _dyld_image_count();
    for i in 0..n {
        let name_ptr = _dyld_get_image_name(i);
        if name_ptr.is_null() { continue; }
        let name = CStr::from_ptr(name_ptr).to_string_lossy();
        if name.contains(path_substr) {
            let h = _dyld_get_image_header(i);
            return h as usize;
        }
    }
    0
}

// --- constructor ---

#[used]
#[link_section = "__DATA,__mod_init_func"]
static INIT: unsafe extern "C" fn() = fcp_patch_init;

#[no_mangle]
unsafe extern "C" fn fcp_patch_init() {
    log("=== libfcp_patch loaded (constructor) ===");

    // Force-load Cloud frameworks BEFORE fishhook, so their GOT is visible.
    for path in [
        b"/System/Library/Frameworks/CloudKit.framework/CloudKit\0" as &[u8],
        b"/Applications/Final Cut Pro Creator Studio.app/Contents/Frameworks/CloudContent.framework/Versions/A/CloudContent\0",
        b"/Applications/Final Cut Pro Creator Studio.app/Contents/Frameworks/PMLCloudContent.framework/Versions/A/PMLCloudContent\0",
    ] {
        let h = dlopen(path.as_ptr() as *const c_char, RTLD_LAZY);
        log(&format!("force dlopen {} -> {:p}",
            std::str::from_utf8(&path[..path.len()-1]).unwrap_or("?"),
            h));
    }

    let rewritten = fishhook_rewrite_all_images();
    log(&format!("=== fishhook: rewrote {} GOT entries ===", rewritten));
    install_cloudkit_hooks();

    // Value-based rewrite for chained-fixups images (like CloudContent)
    // Resolve CloudKit Swift exports via dlsym, then scan all __got.
    let swift_stub = stub_swift_throws as usize;
    let swift_targets: &[&[u8]] = &[
        b"_$sSo10CKDatabaseC8CloudKitE14configuredWith13configuration5group4bodyxSo24CKOperationConfigurationCSg_So0I5GroupCSgxABKXEtKlF\0",
        b"_$sSo10CKRecordIDC8CloudKitE10recordName04zoneB0ABSS_So0a4ZoneB0CtcfC\0",
        b"_$sSo11CKOperationC8CloudKitE11operationIDSSvg\0",
        b"_$sSo16CKQueryOperationC8CloudKitE11desiredKeysSaySSGSgvs\0",
        b"_$sSo16CKQueryOperationC8CloudKitE16queryResultBlockys0F0OySo0A6CursorCSgs5Error_pGcSgvs\0",
        b"_$sSo16CKQueryOperationC8CloudKitE18recordMatchedBlockySo10CKRecordIDC_s6ResultOySo0H0Cs5Error_pGtcSgvs\0",
        b"_$sSo23CKFetchRecordsOperationC8CloudKitE05fetchB11ResultBlockys0G0Oyyts5Error_pGcSgvs\0",
        b"_$sSo7CKQueryC8CloudKitE10recordType9predicateABSS_So11NSPredicateCtcfC\0",
    ];
    let mut vhs: Vec<ValueHook> = Vec::new();
    for sym in swift_targets {
        let addr = resolve_dlsym(sym);
        if addr != 0 {
            let label_str = std::str::from_utf8(&sym[..sym.len()-1]).unwrap_or("?");
            // Statically keep label
            let label_boxed: &'static str = Box::leak(label_str.to_string().into_boxed_str());
            vhs.push(ValueHook { original: addr, replacement: swift_stub, label: label_boxed });
            log(&format!("value_hook: resolved {} -> {:#x}", &label_str[..40.min(label_str.len())], addr));
        } else {
            log(&format!("value_hook: NOT FOUND {:?}", std::str::from_utf8(&sym[..sym.len()-1]).unwrap_or("?")));
        }
    }
    let n_val = value_rewrite_all_images(&vhs);
    log(&format!("=== value_rewrite: {} GOT entries rewritten ===", n_val));

    // Register callback to re-run fishhook on any later image load
    _dyld_register_func_for_add_image(on_image_added);
    log("registered _dyld_register_func_for_add_image");
}

extern "C" {
    fn _dyld_register_func_for_add_image(
        func: unsafe extern "C" fn(*const mach_header_64, isize),
    );
}

static IMAGE_LOAD_COUNT: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_image_added(header: *const mach_header_64, slide: isize) {
    let n = IMAGE_LOAD_COUNT.fetch_add(1, Ordering::SeqCst);
    // Skip first N images (they were already handled in constructor)
    if n < 500 {
        return;
    }
    // Find name
    let mut name = String::new();
    for i in 0.._dyld_image_count() {
        if _dyld_get_image_header(i) == header {
            let np = _dyld_get_image_name(i);
            if !np.is_null() {
                name = CStr::from_ptr(np).to_string_lossy().into_owned();
            }
            break;
        }
    }
    if name.contains("libfcp_patch") || name.contains("/dyld") {
        return;
    }
    // Only interested in frameworks likely to use CloudKit
    if !(name.contains("CloudContent") || name.contains("PMLCloudContent") ||
         name.contains("AppsGen") || name.contains("Flexo")) {
        return;
    }
    let hooks: [HookSpec; 12] = [
        HookSpec {
            name: b"_CTFontManagerRegisterFontsForURL\0",
            replacement: fcp_patch_register_url as *const c_void,
        },
        HookSpec {
            name: b"_CTFontManagerRegisterFontsForURLs\0",
            replacement: fcp_patch_register_urls as *const c_void,
        },
        HookSpec {
            name: b"_CTFontManagerRegisterFontURLs\0",
            replacement: fcp_patch_register_url_list as *const c_void,
        },
        HookSpec {
            name: b"_CTFontManagerRegisterFontDescriptors\0",
            replacement: fcp_patch_register_descriptors as *const c_void,
        },
        HookSpec {
            name: b"_$sSo10CKDatabaseC8CloudKitE14configuredWith13configuration5group4bodyxSo24CKOperationConfigurationCSg_So0I5GroupCSgxABKXEtKlF\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo10CKRecordIDC8CloudKitE10recordName04zoneB0ABSS_So0a4ZoneB0CtcfC\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo11CKOperationC8CloudKitE11operationIDSSvg\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo16CKQueryOperationC8CloudKitE11desiredKeysSaySSGSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo16CKQueryOperationC8CloudKitE16queryResultBlockys0F0OySo0A6CursorCSgs5Error_pGcSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo16CKQueryOperationC8CloudKitE18recordMatchedBlockySo10CKRecordIDC_s6ResultOySo0H0Cs5Error_pGtcSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo23CKFetchRecordsOperationC8CloudKitE05fetchB11ResultBlockys0G0Oyyts5Error_pGcSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo7CKQueryC8CloudKitE10recordType9predicateABSS_So11NSPredicateCtcfC\0",
            replacement: stub_swift_throws as *const c_void,
        },
    ];
    let n = rewrite_image(header, slide, &name, &hooks);
    if n > 0 {
        log(&format!("on_image_added: [{}] late rewrite {} GOT entries", name, n));
    }
}

// ==========================================================================
// fishhook: rewrite __DATA[_CONST],__got entries in all loaded images
// ==========================================================================

const LC_SEGMENT_64: u32 = 0x19;
const LC_SYMTAB: u32 = 0x2;
const LC_DYSYMTAB: u32 = 0xb;
const SECTION_TYPE: u32 = 0xff;
const S_NON_LAZY_SYMBOL_POINTERS: u32 = 0x6;
const S_LAZY_SYMBOL_POINTERS: u32 = 0x7;
const INDIRECT_SYMBOL_ABS: u32 = 0x40000000;
const INDIRECT_SYMBOL_LOCAL: u32 = 0x80000000;

#[repr(C)]
struct mach_header_64 {
    magic: u32,
    cputype: i32,
    cpusubtype: i32,
    filetype: u32,
    ncmds: u32,
    sizeofcmds: u32,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
struct load_command {
    cmd: u32,
    cmdsize: u32,
}

#[repr(C)]
struct segment_command_64 {
    cmd: u32,
    cmdsize: u32,
    segname: [c_char; 16],
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    maxprot: i32,
    initprot: i32,
    nsects: u32,
    flags: u32,
}

#[repr(C)]
struct section_64 {
    sectname: [c_char; 16],
    segname: [c_char; 16],
    addr: u64,
    size: u64,
    offset: u32,
    align: u32,
    reloff: u32,
    nreloc: u32,
    flags: u32,
    reserved1: u32,
    reserved2: u32,
    reserved3: u32,
}

#[repr(C)]
struct symtab_command {
    cmd: u32,
    cmdsize: u32,
    symoff: u32,
    nsyms: u32,
    stroff: u32,
    strsize: u32,
}

#[repr(C)]
struct dysymtab_command {
    cmd: u32,
    cmdsize: u32,
    ilocalsym: u32,
    nlocalsym: u32,
    iextdefsym: u32,
    nextdefsym: u32,
    iundefsym: u32,
    nundefsym: u32,
    tocoff: u32,
    ntoc: u32,
    modtaboff: u32,
    nmodtab: u32,
    extrefsymoff: u32,
    nextrefsyms: u32,
    indirectsymoff: u32,
    nindirectsyms: u32,
    extreloff: u32,
    nextrel: u32,
    locreloff: u32,
    nlocrel: u32,
}

#[repr(C)]
struct nlist_64 {
    n_strx: u32,
    n_type: u8,
    n_sect: u8,
    n_desc: u16,
    n_value: u64,
}

extern "C" {
    fn _dyld_image_count() -> u32;
    fn _dyld_get_image_header(idx: u32) -> *const mach_header_64;
    fn _dyld_get_image_vmaddr_slide(idx: u32) -> isize;
    fn _dyld_get_image_name(idx: u32) -> *const c_char;
    fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
    fn mach_task_self() -> u32;
    fn vm_protect(
        target_task: u32,
        address: u64,
        size: u64,
        set_maximum: u32,
        new_protection: i32,
    ) -> i32;
}

const VM_PROT_READ: i32 = 1;
const VM_PROT_WRITE: i32 = 2;
const VM_PROT_COPY: i32 = 0x10;

const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;

const PAGE_SIZE: usize = 16384;

struct HookSpec {
    name: &'static [u8],
    replacement: *const c_void,
}

// --- Value-based GOT rewrite for chained-fixup binaries ---
// For images using LC_DYLD_CHAINED_FIXUPS, classic indirect symbols are empty.
// Instead we scan every pointer-sized slot in __DATA_CONST,__got for values that
// match one of our target CloudKit function addresses (resolved via dlsym at runtime)
// and rewrite those slots to our stub.

struct ValueHook {
    original: usize,
    replacement: usize,
    label: &'static str,
}

unsafe fn resolve_dlsym(name_with_underscore: &[u8]) -> usize {
    // dlsym needs name WITHOUT leading underscore
    extern "C" {
        fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    // RTLD_DEFAULT = -2 as pointer
    let rtld_default = usize::MAX.wrapping_sub(1) as *mut c_void;
    let name_no_us = &name_with_underscore[1..]; // skip leading _
    // must be null-terminated
    dlsym(rtld_default, name_no_us.as_ptr() as *const c_char) as usize
}

unsafe fn value_rewrite_all_images(hooks: &[ValueHook]) -> usize {
    let n_images = _dyld_image_count();
    let mut total: usize = 0;
    for i in 0..n_images {
        let header = _dyld_get_image_header(i);
        if header.is_null() { continue; }
        let slide = _dyld_get_image_vmaddr_slide(i);
        let name_ptr = _dyld_get_image_name(i);
        let name = if name_ptr.is_null() {
            "<null>".to_string()
        } else {
            CStr::from_ptr(name_ptr).to_string_lossy().into_owned()
        };
        if name.contains("libfcp_patch") || name.contains("/dyld") {
            continue;
        }
        total += value_rewrite_image(header, slide, &name, hooks);
    }
    total
}

unsafe fn value_rewrite_image(
    header: *const mach_header_64,
    slide: isize,
    name: &str,
    hooks: &[ValueHook],
) -> usize {
    let h = &*header;
    let mut cursor = (header as usize + std::mem::size_of::<mach_header_64>()) as *const u8;
    let mut got_sections: Vec<(*mut usize, u64)> = Vec::new();

    for _ in 0..h.ncmds {
        let lc = &*(cursor as *const load_command);
        if lc.cmd == LC_SEGMENT_64 {
            let seg = &*(cursor as *const segment_command_64);
            let segname_bytes = CStr::from_ptr(seg.segname.as_ptr()).to_bytes();
            if segname_bytes == b"__DATA" || segname_bytes == b"__DATA_CONST" {
                let sects = (cursor as usize + std::mem::size_of::<segment_command_64>())
                    as *const section_64;
                for s in 0..seg.nsects {
                    let sect = &*sects.add(s as usize);
                    let sectname_bytes =
                        CStr::from_ptr(sect.sectname.as_ptr()).to_bytes();
                    // Skip __auth_got (arm64e ptrauth) and __objc_* (classes)
                    if sectname_bytes == b"__auth_got" { continue; }
                    // Consider any pointer-ish section
                    let is_ptr_sect = sectname_bytes == b"__got"
                        || sectname_bytes == b"__la_symbol_ptr"
                        || sectname_bytes == b"__nl_symbol_ptr"
                        || sectname_bytes == b"__const"
                        || sectname_bytes == b"__data";
                    if is_ptr_sect {
                        let addr = (sect.addr as isize + slide) as *mut usize;
                        got_sections.push((addr, sect.size));
                    }
                }
            }
        }
        cursor = (cursor as usize + lc.cmdsize as usize) as *const u8;
    }

    let mut rewritten = 0usize;
    for (sect_addr, sect_size) in got_sections {
        let n_ptrs = (sect_size / 8) as usize;
        for i in 0..n_ptrs {
            let slot = sect_addr.add(i);
            let val = *slot;
            for hook in hooks {
                if val == hook.original {
                    let slot_usize = slot as usize;
                    let page_start = (slot_usize & !(PAGE_SIZE - 1)) as u64;
                    let task = mach_task_self();
                    let vm_rw = VM_PROT_READ | VM_PROT_WRITE | VM_PROT_COPY;
                    let r1 = vm_protect(task, page_start, PAGE_SIZE as u64, 0, vm_rw);
                    if r1 != 0 {
                        let m = mprotect(page_start as *mut c_void, PAGE_SIZE, PROT_READ | PROT_WRITE);
                        if m != 0 { continue; }
                    }
                    *slot = hook.replacement;
                    let _ = vm_protect(task, page_start, PAGE_SIZE as u64, 0, VM_PROT_READ);
                    log(&format!(
                        "value_rewrite: [{}] {} @ {:p} {:#x} -> {:#x}",
                        name, hook.label, slot, hook.original, hook.replacement
                    ));
                    rewritten += 1;
                    break;
                }
            }
        }
    }
    rewritten
}

unsafe fn fishhook_rewrite_all_images() -> usize {
    let hooks: [HookSpec; 12] = [
        HookSpec {
            name: b"_CTFontManagerRegisterFontsForURL\0",
            replacement: fcp_patch_register_url as *const c_void,
        },
        HookSpec {
            name: b"_CTFontManagerRegisterFontsForURLs\0",
            replacement: fcp_patch_register_urls as *const c_void,
        },
        HookSpec {
            name: b"_CTFontManagerRegisterFontURLs\0",
            replacement: fcp_patch_register_url_list as *const c_void,
        },
        HookSpec {
            name: b"_CTFontManagerRegisterFontDescriptors\0",
            replacement: fcp_patch_register_descriptors as *const c_void,
        },
        // Swift CloudKit extensions: our swift-throws ASM stub sets X21 = NSError, returns.
        HookSpec {
            name: b"_$sSo10CKDatabaseC8CloudKitE14configuredWith13configuration5group4bodyxSo24CKOperationConfigurationCSg_So0I5GroupCSgxABKXEtKlF\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo10CKRecordIDC8CloudKitE10recordName04zoneB0ABSS_So0a4ZoneB0CtcfC\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo11CKOperationC8CloudKitE11operationIDSSvg\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo16CKQueryOperationC8CloudKitE11desiredKeysSaySSGSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo16CKQueryOperationC8CloudKitE16queryResultBlockys0F0OySo0A6CursorCSgs5Error_pGcSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo16CKQueryOperationC8CloudKitE18recordMatchedBlockySo10CKRecordIDC_s6ResultOySo0H0Cs5Error_pGtcSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo23CKFetchRecordsOperationC8CloudKitE05fetchB11ResultBlockys0G0Oyyts5Error_pGcSgvs\0",
            replacement: stub_swift_throws as *const c_void,
        },
        HookSpec {
            name: b"_$sSo7CKQueryC8CloudKitE10recordType9predicateABSS_So11NSPredicateCtcfC\0",
            replacement: stub_swift_throws as *const c_void,
        },
    ];

    let n_images = _dyld_image_count();
    let mut total: usize = 0;
    for i in 0..n_images {
        let header = _dyld_get_image_header(i);
        if header.is_null() {
            continue;
        }
        let slide = _dyld_get_image_vmaddr_slide(i);
        let name_ptr = _dyld_get_image_name(i);
        let name = if name_ptr.is_null() {
            "<null>".to_string()
        } else {
            CStr::from_ptr(name_ptr).to_string_lossy().into_owned()
        };
        if name.contains("libfcp_patch") || name.contains("/dyld") {
            continue;
        }
        total += rewrite_image(header, slide, &name, &hooks);
    }
    total
}

unsafe fn rewrite_image(
    header: *const mach_header_64,
    slide: isize,
    name: &str,
    hooks: &[HookSpec],
) -> usize {
    let h = &*header;
    let mut cursor = (header as usize + std::mem::size_of::<mach_header_64>()) as *const u8;

    let mut linkedit_base: usize = 0;
    let mut symtab_cmd: *const symtab_command = ptr::null();
    let mut dysymtab_cmd: *const dysymtab_command = ptr::null();
    let mut got_sections: Vec<(*mut *const c_void, u64, u32)> = Vec::new();

    for _ in 0..h.ncmds {
        let lc = &*(cursor as *const load_command);
        match lc.cmd {
            LC_SEGMENT_64 => {
                let seg = &*(cursor as *const segment_command_64);
                let segname_bytes = CStr::from_ptr(seg.segname.as_ptr()).to_bytes();
                if segname_bytes == b"__LINKEDIT" {
                    linkedit_base =
                        (seg.vmaddr as isize + slide - seg.fileoff as isize) as usize;
                }
                if segname_bytes == b"__DATA" || segname_bytes == b"__DATA_CONST" {
                    let sects = (cursor as usize + std::mem::size_of::<segment_command_64>())
                        as *const section_64;
                    for s in 0..seg.nsects {
                        let sect = &*sects.add(s as usize);
                        let sectname_bytes =
                            CStr::from_ptr(sect.sectname.as_ptr()).to_bytes();
                        let sect_type = sect.flags & SECTION_TYPE;
                        let is_pointer_sect = sectname_bytes == b"__got"
                            || sectname_bytes == b"__la_symbol_ptr"
                            || sectname_bytes == b"__nl_symbol_ptr"
                            || sect_type == S_NON_LAZY_SYMBOL_POINTERS
                            || sect_type == S_LAZY_SYMBOL_POINTERS;
                        if is_pointer_sect && sectname_bytes != b"__auth_got" {
                            let addr =
                                (sect.addr as isize + slide) as *mut *const c_void;
                            got_sections.push((addr, sect.size, sect.reserved1));
                        }
                    }
                }
            }
            LC_SYMTAB => {
                symtab_cmd = cursor as *const symtab_command;
            }
            LC_DYSYMTAB => {
                dysymtab_cmd = cursor as *const dysymtab_command;
            }
            _ => {}
        }
        cursor = (cursor as usize + lc.cmdsize as usize) as *const u8;
    }

    if symtab_cmd.is_null() || dysymtab_cmd.is_null() || linkedit_base == 0 {
        return 0;
    }
    if got_sections.is_empty() {
        return 0;
    }

    let symtab = &*symtab_cmd;
    let dysymtab = &*dysymtab_cmd;
    let symbols = (linkedit_base + symtab.symoff as usize) as *const nlist_64;
    let strings = (linkedit_base + symtab.stroff as usize) as *const c_char;
    let indirect = (linkedit_base + dysymtab.indirectsymoff as usize) as *const u32;

    let mut rewritten = 0usize;

    for (sect_addr, sect_size, reserved1) in got_sections {
        let n_ptrs = (sect_size / 8) as u32;
        for i in 0..n_ptrs {
            let ind_idx = reserved1 + i;
            if ind_idx >= dysymtab.nindirectsyms {
                continue;
            }
            let sym_idx = *indirect.add(ind_idx as usize);
            if sym_idx == INDIRECT_SYMBOL_ABS
                || sym_idx == INDIRECT_SYMBOL_LOCAL
                || sym_idx & 0xf0000000 != 0
            {
                continue;
            }
            if sym_idx >= symtab.nsyms {
                continue;
            }
            let sym = &*symbols.add(sym_idx as usize);
            if sym.n_strx >= symtab.strsize {
                continue;
            }
            let sym_name_ptr = strings.add(sym.n_strx as usize);
            let sym_name = CStr::from_ptr(sym_name_ptr).to_bytes_with_nul();
            // Diagnostic: log CKDatabase-related symbol candidates
            if sym_name.len() > 10 && &sym_name[0..10] == b"_$sSo10CKD" {
                let s = std::str::from_utf8(&sym_name[..sym_name.len()-1]).unwrap_or("?");
                log(&format!("fishhook: candidate [{}] sym={}", name, s));
            }
            for hook in hooks {
                if sym_name == hook.name {
                    let slot_addr = sect_addr.add(i as usize);
                    let slot_usize = slot_addr as usize;
                    let page_start = (slot_usize & !(PAGE_SIZE - 1)) as u64;
                    let vm_rw = VM_PROT_READ | VM_PROT_WRITE | VM_PROT_COPY;
                    let task = mach_task_self();
                    let r1 = vm_protect(task, page_start, PAGE_SIZE as u64, 0, vm_rw);
                    if r1 != 0 {
                        let m = mprotect(
                            page_start as *mut c_void,
                            PAGE_SIZE,
                            PROT_READ | PROT_WRITE,
                        );
                        if m != 0 {
                            log(&format!(
                                "fishhook: [{}] vm_protect={} mprotect={} for slot {:p}",
                                name, r1, m, slot_addr
                            ));
                            continue;
                        }
                    }
                    *slot_addr = hook.replacement;
                    let _ = vm_protect(
                        task,
                        page_start,
                        PAGE_SIZE as u64,
                        0,
                        VM_PROT_READ,
                    );
                    rewritten += 1;
                    let hname = std::str::from_utf8(&hook.name[..hook.name.len() - 1])
                        .unwrap_or("?");
                    log(&format!(
                        "fishhook: [{}] {} @ {:p} -> {:p}",
                        name, hname, slot_addr, hook.replacement
                    ));
                    break;
                }
            }
        }
    }
    rewritten
}
