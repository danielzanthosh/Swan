use crate::source::Symbol;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StdType {
    Int,
    Float,
    Bool,
    Char,
    String,
    Unit,
    Never,
    ArrayString,
    OptionInt,
    OptionFloat,
    OptionString,
    ResultInt,
    ResultString,
    ResultUnit,
    FnVoidToInt,
    Never,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct StdFnSig {
    pub module: &'static str,
    pub name: &'static str,
    pub params: &'static [StdType],
    pub ret: StdType,
}

const MATH_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "math",
        name: "abs",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "math",
        name: "abs_f",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "min",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "math",
        name: "max",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "math",
        name: "clamp",
        params: &[StdType::Int, StdType::Int, StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "math",
        name: "pow",
        params: &[StdType::Float, StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "sqrt",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "floor",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "ceil",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "sin",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "cos",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "tan",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "asin",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "acos",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "atan",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "atan2",
        params: &[StdType::Float, StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "log",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "log2",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "log10",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "exp",
        params: &[StdType::Float],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "pi",
        params: &[],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "e",
        params: &[],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "math",
        name: "rand_int",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "math",
        name: "rand_float",
        params: &[],
        ret: StdType::Float,
    },
];

const STRINGS_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "strings",
        name: "trim",
        params: &[StdType::String],
        ret: StdType::String,
    },
    StdFnSig {
        module: "strings",
        name: "to_upper",
        params: &[StdType::String],
        ret: StdType::String,
    },
    StdFnSig {
        module: "strings",
        name: "to_lower",
        params: &[StdType::String],
        ret: StdType::String,
    },
    StdFnSig {
        module: "strings",
        name: "contains",
        params: &[StdType::String, StdType::String],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "strings",
        name: "starts_with",
        params: &[StdType::String, StdType::String],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "strings",
        name: "ends_with",
        params: &[StdType::String, StdType::String],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "strings",
        name: "replace",
        params: &[StdType::String, StdType::String, StdType::String],
        ret: StdType::String,
    },
    StdFnSig {
        module: "strings",
        name: "split",
        params: &[StdType::String, StdType::String],
        ret: StdType::ArrayString,
    },
    StdFnSig {
        module: "strings",
        name: "join",
        params: &[StdType::ArrayString, StdType::String],
        ret: StdType::String,
    },
    StdFnSig {
        module: "strings",
        name: "len",
        params: &[StdType::String],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "strings",
        name: "is_empty",
        params: &[StdType::String],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "strings",
        name: "chars",
        params: &[StdType::String],
        ret: StdType::ArrayString,
    },
];

const IO_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "io",
        name: "read_line",
        params: &[],
        ret: StdType::String,
    },
    StdFnSig {
        module: "io",
        name: "eprint",
        params: &[StdType::String],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "io",
        name: "write",
        params: &[StdType::String],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "io",
        name: "read_int",
        params: &[],
        ret: StdType::OptionInt,
    },
    StdFnSig {
        module: "io",
        name: "read_float",
        params: &[],
        ret: StdType::OptionFloat,
    },
    StdFnSig {
        module: "io",
        name: "input",
        params: &[StdType::String],
        ret: StdType::String,
    },
    StdFnSig {
        module: "io",
        name: "input_int",
        params: &[StdType::String],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "io",
        name: "input_float",
        params: &[StdType::String],
        ret: StdType::Float,
    },
    StdFnSig {
        module: "io",
        name: "print",
        params: &[StdType::String],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "io",
        name: "flush",
        params: &[],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "io",
        name: "stderr",
        params: &[StdType::String],
        ret: StdType::Unit,
    },
];

const FS_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "fs",
        name: "read_file",
        params: &[StdType::String],
        ret: StdType::ResultString,
    },
    StdFnSig {
        module: "fs",
        name: "write_file",
        params: &[StdType::String, StdType::String],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "fs",
        name: "exists",
        params: &[StdType::String],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "fs",
        name: "create_dir",
        params: &[StdType::String],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "fs",
        name: "remove_file",
        params: &[StdType::String],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "fs",
        name: "remove_dir",
        params: &[StdType::String],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "fs",
        name: "read_dir",
        params: &[StdType::String],
        ret: StdType::ArrayString,
    },
    StdFnSig {
        module: "fs",
        name: "copy",
        params: &[StdType::String, StdType::String],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "fs",
        name: "rename",
        params: &[StdType::String, StdType::String],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "fs",
        name: "metadata",
        params: &[StdType::String],
        ret: StdType::ResultString,
    },
];

const ENV_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "env",
        name: "args",
        params: &[],
        ret: StdType::ArrayString,
    },
    StdFnSig {
        module: "env",
        name: "var",
        params: &[StdType::String],
        ret: StdType::OptionString,
    },
    StdFnSig {
        module: "env",
        name: "var_os",
        params: &[StdType::String],
        ret: StdType::OptionString,
    },
    StdFnSig {
        module: "env",
        name: "set_var",
        params: &[StdType::String, StdType::String],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "env",
        name: "remove_var",
        params: &[StdType::String],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "env",
        name: "current_dir",
        params: &[],
        ret: StdType::ResultString,
    },
    StdFnSig {
        module: "env",
        name: "set_current_dir",
        params: &[StdType::String],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "env",
        name: "temp_dir",
        params: &[],
        ret: StdType::ResultString,
    },
    StdFnSig {
        module: "env",
        name: "home_dir",
        params: &[],
        ret: StdType::OptionString,
    },
];

const TIME_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "time",
        name: "now_ms",
        params: &[],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "time",
        name: "sleep_ms",
        params: &[StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "time",
        name: "now_secs",
        params: &[],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "time",
        name: "duration_since",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
];

const SYNC_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "sync",
        name: "spawn",
        params: &[StdType::FnVoidToInt],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "join",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "chan_new",
        params: &[],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "chan_send",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "sync",
        name: "chan_recv",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "chan_try_recv",
        params: &[StdType::Int],
        ret: StdType::ResultInt,
    },
    StdFnSig {
        module: "sync",
        name: "mutex_new",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "mutex_lock_get",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "mutex_set_unlock",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "sync",
        name: "rwlock_new",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "rwlock_read_get",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "rwlock_write_set",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "sync",
        name: "atomic_new",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "atomic_get",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "sync",
        name: "atomic_set",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "sync",
        name: "atomic_add",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Int,
    },
];

const MEM_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "mem",
        name: "box_new",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "box_get",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "box_set",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "mem",
        name: "box_free",
        params: &[StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "mem",
        name: "rc_new",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "rc_clone",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "rc_get",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "rc_count",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "rc_drop",
        params: &[StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "mem",
        name: "cell_new",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "cell_get",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "mem",
        name: "cell_set",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Unit,
    },
];

const COLLECTIONS_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "collections",
        name: "map_new",
        params: &[],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "collections",
        name: "map_set",
        params: &[StdType::Int, StdType::String, StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "collections",
        name: "map_get",
        params: &[StdType::Int, StdType::String],
        ret: StdType::OptionInt,
    },
    StdFnSig {
        module: "collections",
        name: "map_has",
        params: &[StdType::Int, StdType::String],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "collections",
        name: "map_remove",
        params: &[StdType::Int, StdType::String],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "collections",
        name: "map_len",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "collections",
        name: "map_keys",
        params: &[StdType::Int],
        ret: StdType::ArrayString,
    },
    StdFnSig {
        module: "collections",
        name: "set_new",
        params: &[],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "collections",
        name: "set_insert",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "collections",
        name: "set_has",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "collections",
        name: "set_remove",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::Bool,
    },
    StdFnSig {
        module: "collections",
        name: "set_len",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "collections",
        name: "set_values",
        params: &[StdType::Int],
        ret: StdType::ArrayString,
    },
];

const PROCESS_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "process",
        name: "exec",
        params: &[StdType::String],
        ret: StdType::ResultInt,
    },
    StdFnSig {
        module: "process",
        name: "exit",
        params: &[StdType::Int],
        ret: StdType::Never,
    },
    StdFnSig {
        module: "process",
        name: "id",
        params: &[],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "process",
        name: "parent_id",
        params: &[],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "process",
        name: "args",
        params: &[],
        ret: StdType::ArrayString,
    },
];

const NET_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "net",
        name: "tcp_connect",
        params: &[StdType::String, StdType::Int],
        ret: StdType::ResultInt,
    },
    StdFnSig {
        module: "net",
        name: "tcp_write",
        params: &[StdType::Int, StdType::String],
        ret: StdType::ResultInt,
    },
    StdFnSig {
        module: "net",
        name: "tcp_read",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::ResultString,
    },
    StdFnSig {
        module: "net",
        name: "tcp_close",
        params: &[StdType::Int],
        ret: StdType::Unit,
    },
    StdFnSig {
        module: "net",
        name: "tcp_listen",
        params: &[StdType::String, StdType::Int],
        ret: StdType::ResultInt,
    },
    StdFnSig {
        module: "net",
        name: "tcp_accept",
        params: &[StdType::Int],
        ret: StdType::ResultInt,
    },
    StdFnSig {
        module: "net",
        name: "udp_bind",
        params: &[StdType::String, StdType::Int],
        ret: StdType::ResultInt,
    },
    StdFnSig {
        module: "net",
        name: "udp_send",
        params: &[StdType::Int, StdType::String, StdType::String, StdType::Int],
        ret: StdType::ResultUnit,
    },
    StdFnSig {
        module: "net",
        name: "udp_recv",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::ResultString,
    },
    StdFnSig {
        module: "net",
        name: "udp_close",
        params: &[StdType::Int],
        ret: StdType::Unit,
    },
];

const HASH_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "hash",
        name: "hash_string",
        params: &[StdType::String],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "hash",
        name: "hash_int",
        params: &[StdType::Int],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "hash",
        name: "hash_float",
        params: &[StdType::Float],
        ret: StdType::Int,
    },
    StdFnSig {
        module: "hash",
        name: "fnv1a_64",
        params: &[StdType::String],
        ret: StdType::Int,
    },
];

const ITER_FNS: &[StdFnSig] = &[
    StdFnSig {
        module: "iter",
        name: "range",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::ArrayString,
    },
    StdFnSig {
        module: "iter",
        name: "repeat",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::ArrayString,
    },
    StdFnSig {
        module: "iter",
        name: "zip",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::ArrayString,
    },
    StdFnSig {
        module: "iter",
        name: "chain",
        params: &[StdType::Int, StdType::Int],
        ret: StdType::ArrayString,
    },
];

pub fn module_functions(module_name: &str) -> Option<&'static [StdFnSig]> {
    match module_name {
        "math" => Some(MATH_FNS),
        "strings" => Some(STRINGS_FNS),
        "io" => Some(IO_FNS),
        "fs" => Some(FS_FNS),
        "env" => Some(ENV_FNS),
        "time" => Some(TIME_FNS),
        "sync" => Some(SYNC_FNS),
        "mem" => Some(MEM_FNS),
        "collections" => Some(COLLECTIONS_FNS),
        "process" => Some(PROCESS_FNS),
        "net" => Some(NET_FNS),
        "hash" => Some(HASH_FNS),
        "iter" => Some(ITER_FNS),
        _ => None,
    }
}

pub fn symbol_for_std_type(st: StdType) -> Symbol {
    match st {
        StdType::Int => Symbol(0),
        StdType::Float => Symbol(1),
        StdType::Bool => Symbol(2),
        StdType::Char => Symbol(3),
        StdType::String => Symbol(4),
        StdType::Unit => Symbol(5),
        StdType::Never => Symbol(14),
        StdType::ArrayString => Symbol(6),
        StdType::OptionInt => Symbol(7),
        StdType::OptionFloat => Symbol(8),
        StdType::OptionString => Symbol(9),
        StdType::ResultInt => Symbol(10),
        StdType::ResultString => Symbol(11),
        StdType::ResultUnit => Symbol(12),
        StdType::FnVoidToInt => Symbol(13),
        StdType::Never => Symbol(14),
    }
}

pub fn all_modules() -> &'static [&'static str] {
    &[
        "math",
        "strings",
        "io",
        "fs",
        "env",
        "time",
        "sync",
        "mem",
        "collections",
        "process",
        "net",
        "hash",
        "iter",
    ]
}
