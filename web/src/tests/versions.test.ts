import { expect, test } from 'bun:test'

import { negotiateVersions } from '@rentnerproxy/app-contracts'

import app from '../../../app.config.json'
import { negotiatedVersions } from '../../../scripts/dev/runtime.ts'

const negotiated = { appProtocol: '1.0.0', platformApi: '1.1.0', uiBridge: '1.3.0' }

function offer(version: string) {
    return { platformApi: version, appProtocol: version, uiBridge: version }
}

test('A platform negotiates the lower bounds for the app, platform API and UI bridge', () => {
    expect(negotiateVersions(app.requires, offer('1.3.0'))).toEqual(negotiated)
    // The local Platform stub tells the app the same versions.
    expect(negotiatedVersions).toEqual(negotiated)
    // The platform draws the row action dialog from UI kit elements only from UI bridge 1.3.0.
    expect(() => negotiateVersions(app.requires, offer('1.2.0'))).toThrow(
        'The environment does not offer the protocol versions the manifest requires.',
    )
})

test('A platform without result filtering cannot install the app', () => {
    const environment = { ...offer('1.3.0'), platformApi: '1.0.0' }
    expect(() => negotiateVersions(app.requires, environment)).toThrow(
        'The environment does not offer the protocol versions the manifest requires.',
    )
})

test('A manifest requiring platform API 2.0.0 is refused by a platform of major 1', () => {
    const requires = { ...app.requires, platformApi: '>=2.0.0 <3.0.0' }
    for (const version of ['1.0.0', '1.1.0']) {
        expect(() => negotiateVersions(requires, offer(version))).toThrow(
            'The environment does not offer the protocol versions the manifest requires.',
        )
    }
})
