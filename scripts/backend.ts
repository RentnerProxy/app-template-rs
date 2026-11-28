import { join, resolve } from 'node:path'

const core = resolve(import.meta.dir, '../core')

export type BackendProfile = 'debug' | 'release'

/** Where Cargo writes the backend binary. A relative CARGO_TARGET_DIR is relative to core/. */
export function backendPath(profile: BackendProfile) {
    const target = process.env.CARGO_TARGET_DIR
    return join(target ? resolve(core, target) : join(core, 'target'), profile, 'app')
}

/** Compile the backend with the toolchain of core/rust-toolchain.toml and the locked crates. */
export async function buildBackend(profile: BackendProfile) {
    const cargo = Bun.spawn(
        ['cargo', 'build', '--locked', ...(profile === 'release' ? ['--release'] : [])],
        { cwd: core, stdout: 'inherit', stderr: 'inherit' },
    )
    if ((await cargo.exited) !== 0) throw new Error('Greeting backend compilation failed')
    return backendPath(profile)
}
