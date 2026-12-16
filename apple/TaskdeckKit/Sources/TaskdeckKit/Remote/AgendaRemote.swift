import Foundation
import TaskdeckAPI

/// The server's agenda and time block endpoints, as ``AgendaStore`` sees them.
public protocol AgendaRemote: Sendable {
    /// The blocks and events from `first` to `last`, at most 63 days.
    func agenda(from first: DueDate, to last: DueDate) async throws -> Agenda
    func block(id: String) async throws -> TimeBlock
    func createBlock(_ draft: BlockDraft) async throws
    /// Sends what differs between `block` and `draft`.
    func updateBlock(_ block: TimeBlock, to draft: BlockDraft) async throws
    /// Deletes a block, every day of it if it repeats.
    func deleteBlock(id: String) async throws
    /// Drops one day of a repeating block.
    func skipBlock(id: String, on day: DueDate) async throws
}

extension APIRemote: AgendaRemote {
    public func agenda(from first: DueDate, to last: DueDate) async throws -> Agenda {
        switch try await client.getAgenda(query: .init(from: first.description, to: last.description)) {
        case .ok(let response):
            let body = try response.body.json
            return Agenda(
                blocks: try body.blocks.map(BlockOccurrence.init),
                events: try (body.events ?? []).map(CalendarEvent.init),
                calendarError: body.calendarError
            )
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func block(id: String) async throws -> TimeBlock {
        switch try await client.getBlock(path: .init(id: id)) {
        case .ok(let response): return try TimeBlock(response.body.json)
        case .unauthorized: throw RemoteError.unauthorized
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func createBlock(_ draft: BlockDraft) async throws {
        let body = Components.Schemas.NewBlock(
            date: draft.date.description,
            minutes: Int32(draft.minutes),
            protected: draft.isProtected,
            recurrence: draft.recurrence,
            start: draft.start.description,
            taskId: draft.taskID,
            title: draft.title.isEmpty ? nil : draft.title
        )
        switch try await client.createBlock(body: .json(body)) {
        case .created: return
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func updateBlock(_ block: TimeBlock, to draft: BlockDraft) async throws {
        let patch = BlockPatchBody(from: block.draft, to: draft)
        guard !patch.isEmpty else { return }
        switch try await client.updateBlock(path: .init(id: block.id), body: .json(patch)) {
        case .ok: return
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func deleteBlock(id: String) async throws {
        switch try await client.deleteBlock(path: .init(id: id)) {
        case .noContent: return
        case .unauthorized: throw RemoteError.unauthorized
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }

    public func skipBlock(id: String, on day: DueDate) async throws {
        switch try await client.skipBlock(path: .init(id: id), body: .json(.init(date: day.description))) {
        case .ok: return
        case .unauthorized: throw RemoteError.unauthorized
        case .badRequest(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .notFound(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .unprocessableContent(let r): throw try Self.problem(r.body.applicationProblemJson)
        case .undocumented(let status, _): throw RemoteError.unexpected(status: status)
        }
    }
}

// MARK: - Mapping from and to the generated types

extension BlockPatchBody {
    /// The fields that differ between two versions of a block.
    init(from old: BlockDraft, to new: BlockDraft) {
        self.init(
            title: old.title == new.title ? nil : new.title,
            date: old.date == new.date ? nil : new.date.description,
            start: old.start == new.start ? nil : new.start.description,
            minutes: old.minutes == new.minutes ? nil : Int32(new.minutes),
            taskId: old.taskID == new.taskID ? nil : new.taskID.map(PatchField.set) ?? .clear,
            protected: old.isProtected == new.isProtected ? nil : new.isProtected.map(PatchField.set) ?? .clear,
            recurrence: old.recurrence == new.recurrence ? nil : new.recurrence.map(PatchField.set) ?? .clear
        )
    }
}

extension TimeBlock {
    init(_ block: Components.Schemas.Block) throws {
        self.init(id: block.id, draft: BlockDraft(
            taskID: block.taskId, title: block.title, date: try serverDate(block.date), start: try serverTime(block.start),
            minutes: Int(block.minutes), isProtected: block.protected, recurrence: block.recurrence
        ))
    }
}

extension BlockOccurrence {
    init(_ block: Components.Schemas.AgendaBlock) throws {
        self.init(
            blockID: block.blockId, date: try serverDate(block.date), start: try serverTime(block.start),
            minutes: Int(block.minutes), title: block.title, taskID: block.taskId, isDone: block.done,
            isProtected: block.isProtected, repeats: block.repeats, clashes: block.clashes ?? []
        )
    }
}

extension CalendarEvent {
    init(_ event: Components.Schemas.CalendarEvent) throws {
        self.init(
            eventID: event.id, calendarID: event.calendarId, calendarName: event.calendarName, color: event.color,
            title: event.title, startDate: try serverDate(event.startDate), startTime: try event.startTime.map(serverTime),
            endDate: try serverDate(event.endDate), endTime: try event.endTime.map(serverTime), isBusy: event.busy,
            // Only ever a web page: never open another app because a server said so.
            link: event.htmlLink.flatMap(URL.init(string:)).flatMap { $0.scheme == "https" ? $0 : nil },
            joinURL: event.joinUrl.flatMap(URL.init(string:)).flatMap { $0.scheme == "https" ? $0 : nil },
            location: event.location,
            details: event.description,
            attendees: (event.attendees ?? []).map { person in
                CalendarEvent.Attendee(
                    name: person.name, email: person.email,
                    response: CalendarEvent.Attendee.Response(rawValue: person.response.rawValue) ?? .needsAction,
                    isSelf: person.isSelf, isOrganizer: person.isOrganizer
                )
            }
        )
    }
}

private func serverDate(_ text: String) throws -> DueDate {
    guard let date = DueDate(text) else { throw RemoteError.problem(status: 0, title: "Bad date from server", detail: text) }
    return date
}

private func serverTime(_ text: String) throws -> DueTime {
    guard let time = DueTime(text) else { throw RemoteError.problem(status: 0, title: "Bad time from server", detail: text) }
    return time
}
