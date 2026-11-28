import { expect, test } from 'bun:test'

import { negotiateVersions } from '@rentnerproxy/app-contracts'

import app from '../../../app.config.json'
import { negotiatedVersions } from '../../../scripts/dev/runtime.ts'

const negotiated = { appProtocol: '1.0.0', platformApi: '1.0.0', uiBridge: '1.0.0' }

function offer(version: string) {
    return { platformApi: version, appProtocol: version, uiBridge: version }
}

test('A platform offering protocol 1.0.0 or 1.1.0 negotiates 1.0.0 for the manifest', () => {
    // The lower bound of each range, so the app keeps 1.0.0 on a 1.1.0 platform.
    expect(negotiateVersions(app.requires, offer('1.0.0'))).toEqual(negotiated)
    expect(negotiateVersions(app.requires, offer('1.1.0'))).toEqual(negotiated)
    // The local Platform stub tells the app the same versions.
    expect(negotiatedVersions).toEqual(negotiated)
})

test('A manifest requiring platform API 2.0.0 is refused by a platform of major 1', () => {
    const requires = { ...app.requires, platformApi: '>=2.0.0 <3.0.0' }
    for (const version of ['1.0.0', '1.1.0']) {
        expect(() => negotiateVersions(requires, offer(version))).toThrow(
            'The environment does not offer the protocol versions the manifest requires.',
        )
    }
})
