// performance.now() and performance.timeOrigin (High Resolution Time), as scripts that
// time their own work expect them (0324). The VM reads no clock: both come from the
// host's clock (Vm::set_now) and the run's time origin (Vm::set_time_origin), so the
// value moves between slices, not inside one. The object is frozen once the prelude ran
// (Vm::install_prelude): one per VM, nothing for a script to replace on it.

/**
 * The performance object: an ordinary object whose Symbol.toStringTag is "Performance".
 * @value globalThis.performance
 * @attributes writable configurable
 */
function PerformanceObject(): Obj {
  return ObjectCreate(RealmIntrinsic("ObjectPrototype"));
}

/**
 * performance [ %Symbol.toStringTag% ].
 * @value performance[Symbol.toStringTag]
 * @attributes configurable
 */
function PerformanceToStringTag(): Str {
  return "Performance";
}

/**
 * performance.now ( ): ms since the run's time origin, with the host clock's precision.
 * @builtin performance.now
 */
function PerformanceNowBuiltin(): f64 {
  return PerformanceNow();
}

/**
 * get performance.timeOrigin: the host time (ms since the epoch) the run began.
 * @getter performance.timeOrigin
 */
function PerformanceTimeOriginGetter(): f64 {
  return PerformanceTimeOrigin();
}
