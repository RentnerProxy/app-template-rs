import { join } from 'node:path'

import { buildBackend } from './backend.ts'
import { buildUi } from './build-ui.ts'
import { startDevHost } from './dev/host.ts'

const root = join(import.meta.dir, '..')
const uiDirectory = join(root, 'dist/dev-ui')
// Optional: a disposable PostgreSQL superuser URL for the app database.
const databaseAdminUrl = process.env.APP_DEV_DATABASE_URL
const stopped = Promise.withResolvers<void>()
const stop = () => stopped.resolve()
process.once('SIGINT', stop)
process.once('SIGTERM', stop)

try {
    await buildUi(uiDirectory)
    const executable = await buildBackend('debug')
    const host = await startDevHost({
        uiDirectory,
        executable,
        dataDirectory: join(root, '.app-dev/data'),
        ...(databaseAdminUrl && { databaseAdminUrl }),
    })
    try {
        console.log('Local Platform stub running at ' + host.url.href)
        const code = await Promise.race([host.exited, stopped.promise])
        if (code !== undefined) throw new Error('Greeting app stopped with exit code ' + code)
    } finally {
        await host.stop()
    }
} finally {
    process.removeListener('SIGINT', stop)
    process.removeListener('SIGTERM', stop)
}
