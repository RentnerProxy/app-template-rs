import { join, resolve } from 'node:path'

const core = resolve(import.meta.dir, '../core')

export type BackendProfile = 'debug' | 'release'

type CargoMessage = {
    reason?: string
    target?: { name?: string; kind?: string[] }
    executable?: string | null
}

/**
 * Where Cargo writes the backend binary by default. It honors the target directory and target
 * triple from the environment, relative to core/ like Cargo itself; settings from a Cargo
 * configuration file are not read, so set GREETING_APP_EXECUTABLE for the runtime test then.
 */
export function backendPath(profile: BackendProfile) {
    const target = process.env.CARGO_TARGET_DIR || process.env.CARGO_BUILD_TARGET_DIR
    const triple = process.env.CARGO_BUILD_TARGET
    const directory = target ? resolve(core, target) : join(core, 'target')
    return join(directory, ...(triple ? [triple] : []), profile, 'app')
}

/**
 * Compile the backend with the toolchain of core/rust-toolchain.toml and the locked crates, and
 * return the binary that Cargo reports. Aborting the signal stops the compiler.
 */
export async function buildBackend(profile: BackendProfile, signal?: AbortSignal) {
    signal?.throwIfAborted()
    const cargo = Bun.spawn(
        [
            'cargo',
            'build',
            '--locked',
            '--message-format=json-render-diagnostics',
            ...(profile === 'release' ? ['--release'] : []),
        ],
        { cwd: core, stdout: 'pipe', stderr: 'inherit', ...(signal && { signal }) },
    )
    const [output, code] = await Promise.all([new Response(cargo.stdout).text(), cargo.exited])
    signal?.throwIfAborted()
    if (code !== 0) throw new Error('Greeting backend compilation failed')
    const executable = output
        .split('\n')
        .filter((line) => line.startsWith('{'))
        .map((line) => JSON.parse(line) as CargoMessage)
        .find(
            (message) =>
                message.reason === 'compiler-artifact' &&
                message.target?.name === 'app' &&
                message.target.kind?.includes('bin'),
        )?.executable
    if (!executable) throw new Error('Cargo did not report the Greeting backend binary')
    return executable
}
