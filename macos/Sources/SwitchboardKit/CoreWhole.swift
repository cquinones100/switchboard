import Foundation

/// What a PR and a ticket hold once they are read whole
/// (crates/protocol/src/whole.rs).
extension Core {
    public struct PrAbout: Codable, Equatable {
        public let by: Person
        public let opened: Millis?
        /// The branch it goes into, and its own.
        public let base: String
        public let head: String
        public let commits: Int
        public let added: Int
        public let removed: Int
        /// None once it is merged or closed.
        public let merge: Merge?
        /// Every check's, of which `WholePr.checks` names the first hundred.
        public let checks: CheckCounts
        public let comments: [Comment]
        public let threads: [Comment]
        public let threadsLeft: Int
        public let reviewers: [Reviewer]
        public let files: [ChangedFile]
        public let filesInAll: Int
    }

    public struct Person: Codable, Equatable {
        /// None for an account since deleted.
        public let name: String?
        public let isBot: Bool
    }

    public struct Merge: Codable, Equatable {
        public let state: MergeState
        public let line: String
        public let said: String
        public let reasons: [String]
        public let checksFail: Bool
        public let conflicts: Bool
    }

    public enum MergeState: String, Codable { case ready, behind, blocked, waiting, queued }

    public struct Comment: Codable, Equatable, Identifiable {
        public let id: String
        public let by: Person
        public let byAuthor: Bool
        public let at: Millis?
        public let text: String
        public let url: String?
        public let place: CodePlace?
        public let replies: [CommentReply]
        /// How many it has, of which `replies` may have only the last.
        public let repliesInAll: Int
    }

    public struct CodePlace: Codable, Equatable {
        public let path: String
        public let line: Int?
        public let code: String?
    }

    public struct CommentReply: Codable, Equatable {
        /// None for one of a PR's.
        public let id: String?
        public let by: Person
        public let at: Millis?
        public let text: String
    }

    public struct Reviewer: Codable, Equatable {
        public let name: String
        public let said: Reviewed
    }

    public enum Reviewed: String, Codable {
        case requested, approved, commented, dismissed
        case requestedAgain = "requested_again"
        case changesAsked = "changes_asked"
    }

    public struct ChangedFile: Codable, Equatable {
        public let path: String
        public let added: Int
        public let removed: Int
    }

    public struct TicketAbout: Codable, Equatable {
        public let by: Person
        public let opened: Millis?
        public let assignees: [String]
        public let priority: String?
        public let estimate: String?
        public let labels: [String]
        public let project: String?
        public let cycle: String?
        public let milestone: String?
        public let parent: OtherTicket?
        public let subIssues: [OtherTicket]
        public let related: [RelatedTicket]
        public let prs: [LinkedPr]
        public let links: [Link]
        public let comments: [Comment]
    }

    public struct OtherTicket: Codable, Equatable {
        /// As its service writes it.
        public let name: String
        public let title: String
        public let url: String?
        public let line: String
        public let state: TicketState?
    }

    public struct RelatedTicket: Codable, Equatable {
        public let how: Relation
        public let ticket: OtherTicket
    }

    public enum Relation: String, Codable { case blocks, duplicates, related }

    public struct LinkedPr: Codable, Equatable {
        public let number: Int
        public let title: String
        public let url: String
        public let state: PrState?
    }

    public struct Link: Codable, Equatable {
        public let title: String
        public let url: String
    }
}
