/**
 * Shared geometry tolerances for the tools.
 *
 * World units are meters. Mirrors `kernel::tol::MAKING` (crates/kernel/src/tol.rs):
 * 1e-5 world units, which is 0.01 mm. Two picks closer than this are the same
 * point as far as a person is concerned, so a tool screens them itself rather
 * than sending them to the kernel.
 */
export const MAKING_TOL = 1e-5
