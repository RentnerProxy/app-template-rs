// Test the backend's database connection against a disposable app database: provision it like
// the platform, hand the backend test the private URL file and drop the database afterwards.
import { randomBytes } from 'node:crypto'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

import { queryAdminUrl } from '../web/src/tests/support/database.ts'
import { dropDevDatabase, provisionDevDatabase } from './dev/database.ts'

// A disposable PostgreSQL superuser URL, for example from the CI service container.
const adminUrl = process.env.APP_TEST_DATABASE_URL
if (!adminUrl) throw new Error('Set APP_TEST_DATABASE_URL to a disposable PostgreSQL superuser URL')

// Provisioning and teardown connect with the same identity.
const admin = queryAdminUrl(adminUrl)
const name = 'rust_' + randomBytes(6).toString('hex')
const directory = await mkdtemp(join(tmpdir(), 'greeting-database-'))
try {
    const urlFile = join(directory, 'database-url')
    const url = await provisionDevDatabase(admin, name)
    await writeFile(urlFile, url + '\n', { mode: 0o400 })
    const cargo = Bun.spawn(['cargo', 'test', '--locked', '--test', 'database'], {
        cwd: resolve(import.meta.dir, '../core'),
        env: { ...process.env, APP_TEST_DATABASE_URL_FILE: urlFile },
        stdout: 'inherit',
        stderr: 'inherit',
    })
    process.exitCode = await cargo.exited
} finally {
    await rm(directory, { recursive: true, force: true })
    await dropDevDatabase(admin, name)
}
