import { isRecord, isRecordId, readGreeting } from './greeting.ts'

/** `{ hostId, greeting }` of a save: a valid greeting, or null to remove the host's greeting. */
export function readHostGreetingSave(
    value: unknown,
): { hostId: string; greeting: string | null } | undefined {
    if (!isRecord(value) || Object.keys(value).length !== 2 || !isRecordId(value.hostId)) return
    if (value.greeting === null) return { hostId: value.hostId, greeting: null }
    const greeting = readGreeting({ greeting: value.greeting })
    return greeting === undefined ? undefined : { hostId: value.hostId, greeting }
}
