import { isRecord, maxGreetingLength, readGreeting } from './greeting.ts'

const proxyHostId = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/u

/** A platform proxy host ID: a lowercase UUID, as the platform passes it to host operations. */
export function isProxyHostId(value: unknown): value is string {
    return typeof value === 'string' && proxyHostId.test(value)
}

/** A greeting for a host table cell: valid, and at most 120 UTF-16 units as the platform counts. */
export function readHostGreeting(value: unknown): string | undefined {
    const greeting = readGreeting({ greeting: value })
    return greeting !== undefined && greeting.length <= maxGreetingLength ? greeting : undefined
}

/** `{ hostId, greeting }` of a save: a valid greeting, or null to remove the host's greeting. */
export function readHostGreetingSave(
    value: unknown,
): { hostId: string; greeting: string | null } | undefined {
    if (!isRecord(value) || Object.keys(value).length !== 2 || !isProxyHostId(value.hostId)) return
    if (value.greeting === null) return { hostId: value.hostId, greeting: null }
    const greeting = readHostGreeting(value.greeting)
    return greeting === undefined ? undefined : { hostId: value.hostId, greeting }
}
