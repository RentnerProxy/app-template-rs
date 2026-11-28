import { expect, test } from 'bun:test'
import { randomBytes, randomUUID } from 'node:crypto'
import { mkdtemp, rm } from 'node:fs/promises'
import { join } from 'node:path'

import { parseProtocolDocument } from '@rentnerproxy/app-contracts'

import app from '../../../app.config.json'
import { startDevCore } from '../../../scripts/dev/core.ts'
import { negotiatedVersions } from '../../../scripts/dev/runtime.ts'

const installationId = 'greeting-fixture'
const notification = {
    category: 'greeting',
    severity: 'info',
    title: 'Greeting saved',
    message: 'A new greeting is live.',
}

test.skipIf(process.platform !== 'linux')(
    'A change whose body arrives after a supersede does not apply',
    async () => {
        const directory = await mkdtemp('/tmp/rentnerproxy-core-')
        const socket = join(directory, 'core.sock')
        const credential = randomBytes(32).toString('base64url')
        const core = startDevCore({
            socket,
            credential,
            context: parseProtocolDocument('PlatformContext', {
                appId: app.id,
                installationId,
                generation: 1,
                runtimeProfile: app.requires.runtimeProfile,
                versions: negotiatedVersions,
                capabilities: [{ id: 'notifications.publish.v1', scope: 'installation' }],
            }),
        })
        try {
            const body = new TextEncoder().encode(JSON.stringify(notification))
            const half = Math.floor(body.length / 2)
            const rest = Promise.withResolvers<void>()
            const response = fetch('http://localhost/platform/v1/notifications', {
                unix: socket,
                method: 'POST',
                headers: {
                    Authorization: 'Bearer ' + credential,
                    'X-App-Installation': installationId,
                    'X-App-Generation': '1',
                    'Content-Type': 'application/json',
                    'Idempotency-Key': randomUUID(),
                },
                // The headers pass the generation check; the rest of the body follows the supersede.
                body: new ReadableStream<Uint8Array>({
                    async start(controller) {
                        controller.enqueue(body.subarray(0, half))
                        await rest.promise
                        controller.enqueue(body.subarray(half))
                        controller.close()
                    },
                }),
                signal: AbortSignal.timeout(5_000),
            })
            // Supersede only once the stub passed its first generation check and reads the body.
            while (core.bodyReads() === 0) await Bun.sleep(5)
            core.supersede()
            rest.resolve()
            const stale = await response
            expect(stale.status).toBe(412)
            expect(await stale.json()).toMatchObject({ status: 412, code: 'staleGeneration' })
            expect(core.notifications).toStrictEqual([])
        } finally {
            await core.stop()
            await rm(directory, { recursive: true, force: true })
        }
    },
)
