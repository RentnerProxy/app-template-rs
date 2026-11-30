import { expect, test } from 'bun:test'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import { hostTableCellsResult } from '@rentnerproxy/app-contracts/schemas'

import app from '../../../app.config.json'
import { negotiatedVersions, startDevRuntime } from '../../../scripts/dev/runtime.ts'
import { defaultGreeting } from '../lib/greeting.ts'

// One proxy host table page: 100 platform host IDs, which must fit the backend's body limit.
const proxyHostIds = Array.from(
    { length: 100 },
    (_, index) => `0198d98a-0000-7000-8000-${String(index).padStart(12, '0')}`,
)

test.skipIf(process.platform !== 'linux')(
    'The backend runs with the versions the platform negotiated and reports them',
    async () => {
        const dataDirectory = await mkdtemp(join(tmpdir(), 'greeting-runtime-test-'))
        const executable = process.env.GREETING_APP_EXECUTABLE
        const options = { dataDirectory, ...(executable && { executable }) }
        try {
            // 1.0.0 for this manifest's `>=1.0.0` ranges, 1.1.0 for an app that requires 1.1.0.
            for (const version of ['1.0.0', '1.1.0']) {
                const versions = {
                    ...negotiatedVersions,
                    appProtocol: version,
                    platformApi: version,
                }
                const runtime = await startDevRuntime({ ...options, versions })
                try {
                    const ready = await (await runtime.fetchApp('ready')).json()
                    expect(ready).toMatchObject({ protocolVersion: version })
                } finally {
                    await runtime.stop()
                }
            }
        } finally {
            await rm(dataDirectory, { recursive: true, force: true })
        }
    },
    15_000,
)

test.skipIf(process.platform !== 'linux')(
    'Greeting uses scoped v1 IPC and persists across restart',
    async () => {
        const dataDirectory = await mkdtemp(join(tmpdir(), 'greeting-runtime-test-'))
        const executable = process.env.GREETING_APP_EXECUTABLE
        const options = { dataDirectory, ...(executable && { executable }) }
        const greeting = 'Gude from the runtime smoke!'

        try {
            await expect(startDevRuntime({ ...options, rejectContext: true })).rejects.toThrow(
                'Greeting app exited before readiness',
            )
            const first = await startDevRuntime(options)
            try {
                expect(first.contextCalls()).toBe(1)
                const context = await first.fetchCore()
                expect(context.status).toBe(200)
                expect(await context.json()).toStrictEqual({
                    appId: app.id,
                    installationId: first.installationId,
                    generation: first.generation,
                    runtimeProfile: app.requires.runtimeProfile,
                    versions: { appProtocol: '1.0.0', platformApi: '1.0.0', uiBridge: '1.3.0' },
                    capabilities: app.capabilities,
                })
                const deniedContext = await first.fetchCore({ credential: 'a'.repeat(43) })
                expect(deniedContext.status).toBe(401)
                expect(await deniedContext.json()).toMatchObject({
                    status: 401,
                    code: 'appCredentialRejected',
                })
                expect(first.contextCalls()).toBe(2)
                const health = await first.fetchApp('health')
                expect(health.status).toBe(200)
                expect(await health.json()).toStrictEqual({ healthy: true })
                const ready = await first.fetchApp('ready')
                expect(ready.status).toBe(200)
                expect(await ready.json()).toStrictEqual({
                    ready: true,
                    protocolVersion: '1.0.0',
                    dataVersion: app.data.targetVersion,
                    providers: [],
                })
                const initial = await first.callGreeting('get-greeting', {})
                expect(initial.status).toBe(200)
                expect(await initial.json()).toStrictEqual({ greeting: defaultGreeting })
                const save = await first.callGreeting('save-greeting', { greeting })
                expect(save.status).toBe(200)
                expect(await save.json()).toStrictEqual({ greeting })
                const stored = await first.callGreeting('get-greeting', {})
                expect(stored.status).toBe(200)
                expect(await stored.json()).toStrictEqual({ greeting })
                const hostSave = await first.callOperation('save-host-greeting', {
                    hostId: proxyHostIds[7],
                    greeting: 'Moin!',
                })
                expect(hostSave.status).toBe(200)
                expect(await hostSave.json()).toStrictEqual({
                    hostId: proxyHostIds[7],
                    greeting: 'Moin!',
                })
            } finally {
                await first.stop()
            }

            const restarted = await startDevRuntime({
                ...options,
                generation: 2,
                launcher: 'candidate',
            })
            try {
                expect(restarted.contextCalls()).toBe(1)
                const staleScope = { generation: 1 }
                const staleContext = await restarted.fetchCore(staleScope)
                expect(staleContext.status).toBe(403)
                expect(await staleContext.json()).toMatchObject({
                    status: 403,
                    code: 'installationContextRejected',
                })
                const staleWrite = await restarted.callGreeting(
                    'save-greeting',
                    { greeting: 'A stale installation tried to write' },
                    'stale-write',
                    staleScope,
                )
                expect(staleWrite.status).toBe(403)
                expect(await staleWrite.json()).toMatchObject({ code: 'scopeDenied', status: 403 })
                const persisted = await restarted.callGreeting('get-greeting', {})
                expect(persisted.status).toBe(200)
                expect(await persisted.json()).toStrictEqual({ greeting })
                // The greeting column of a full table page: one cell, for the host with a greeting.
                const column = await restarted.callOperation('get-host-greetings', { proxyHostIds })
                expect(column.status).toBe(200)
                const cells = await column.json()
                expect(cells).toStrictEqual({
                    cells: [{ proxyHostId: proxyHostIds[7], text: 'Moin!' }],
                })
                expect(hostTableCellsResult.parse(cells) as unknown).toEqual(cells)
            } finally {
                await restarted.stop()
            }
        } finally {
            await rm(dataDirectory, { recursive: true, force: true })
        }
    },
    15_000,
)
