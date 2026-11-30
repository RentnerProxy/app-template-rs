import { expect, test } from 'bun:test'

import openapi from '../../../api/openapi.json'

test('The API document declares the host operations with the access the platform enforces', () => {
    const paths = openapi.paths as Record<string, { post: Record<string, unknown> }>
    expect(paths['/app/v1/api/get-host-greetings']?.post['x-rentnerproxy-access']).toEqual({
        permissionKey: 'greeting-read',
        results: {
            capability: { id: 'proxy.hosts.read.v1', scope: 'proxyHosts' },
            listField: 'cells',
            resourceIdField: 'proxyHostId',
        },
    })
    for (const [operation, key] of [
        ['get-host-greeting', 'greeting-read'],
        ['save-host-greeting', 'greeting-write'],
    ] as const) {
        expect(paths[`/app/v1/api/${operation}`]?.post['x-rentnerproxy-access']).toEqual({
            permissionKey: key,
            resource: {
                capability: { id: 'proxy.hosts.read.v1', scope: 'proxyHosts' },
                resourceIdField: 'hostId',
            },
        })
    }
})
