import ShellProtocol

/// The objects a read looked at, in the order of the accessibility tree: what its controls are in,
/// and what stands around them.
public struct ReadTree: Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        /// Static text: its words are its value, which the read does not ask for.
        case text
        case heading
        case other
    }

    public struct Node: Equatable, Sendable {
        /// Where in the tree what holds it is; nil for the window.
        public var parent: Int?
        /// For a control, listed or not.
        public var role: ElementRole?
        public var kind: Kind
        /// What it is called; for a text, what it says once that was asked.
        public var name: String?
        /// Its place in the table, for a control that is listed.
        public var control: Int?

        public init(
            parent: Int?, role: ElementRole? = nil, kind: Kind = .other, name: String? = nil, control: Int? = nil
        ) {
            self.parent = parent
            self.role = role
            self.kind = kind
            self.name = name
            self.control = control
        }
    }

    public var nodes: [Node] = []

    public init() {}
}

/// What tells controls of one name apart ("Report" in March's row and in April's), for whoever has
/// to say which one is meant. A rule over what a read has seen, for every app alike.
///
/// A control is in things that hold no other of its kind and name: a row, a card, a dialog. What
/// the nearest of them is called or first says is taken, unless one of the others would get the
/// same; then what comes next in it, then in the one around it, and at last the heading the control
/// stands under. A row is told by what else is in it. What still tells nothing is left out.
extension ElementRules {
    /// A read asks for at most this many texts to tell controls apart.
    public static let textsRead = 64

    /// The controls that say what they stand for, where a button's name says what it does.
    private static let telling: Set<ElementRole> = [.link, .row, .checkbox, .radioButton, .switch]

    private struct Called: Hashable {
        var role: ElementRole
        var name: String?
    }

    /// `items` with `within` of those that share their role and name, or their role and having no
    /// name; `tree` is where they were read, and `among` which names count. `text` gives what the
    /// static text at a place in the tree says, nil when it says nothing or there is no time left.
    /// It is asked at most `textsRead` times, never twice for one, and not at all when no two
    /// controls are called the same.
    public static func toldApart(
        _ items: [FoundElement], in tree: ReadTree, among: (String?) -> Bool = { _ in true }, text: (Int) -> String?
    ) -> [FoundElement] {
        var alike: [Called: [Int]] = [:]
        var called: [Called] = []
        for (place, node) in tree.nodes.enumerated() {
            guard let control = node.control, among(items[control].name) else { continue }
            let name = Called(role: items[control].role, name: items[control].name)
            if alike[name] == nil { called.append(name) }
            alike[name, default: []].append(place)
        }
        called.removeAll { alike[$0]!.count < 2 }
        guard !called.isEmpty else { return items }

        var items = items
        var around = Surroundings(tree, items, telling: telling)
        for name in called {
            let places = alike[name]!
            var searches = places.indices.map { k in
                around.search(
                    places[k], before: k > 0 ? places[k - 1] : nil, after: k + 1 < places.count ? places[k + 1] : nil)
            }
            var said = [String?](repeating: nil, count: places.count)
            var open = Array(places.indices)
            while !open.isEmpty {
                for k in open { said[k] = around.next(&searches[k], own: name.name, text: text) }
                var times: [String: Int] = [:]
                for words in said.compactMap({ $0 }) { times[words, default: 0] += 1 }
                open.removeAll { said[$0].map { times[$0]! == 1 } ?? true }
            }
            for (place, words) in zip(places, said) { items[tree.nodes[place].control!].within = words }
        }
        return items
    }
}

/// The texts around the controls of a read, one after another.
private struct Surroundings {
    /// How far the look around one control has come.
    struct Search {
        let at: Int
        /// The nearest others of its name, before and after it in the tree.
        let before: Int?
        let after: Int?
        /// The thing looked through, the next of what is in it, and what of it was looked through
        /// already.
        var scope: Int
        var next: Int
        var done: Range<Int>
        var heading = false
    }

    private var nodes: [ReadTree.Node]
    /// Where what is in each object ends: all of it follows the object in the tree's order.
    private let ends: [Int]
    private let headings: [Int]
    private let controls: [FoundElement]
    private let telling: Set<ElementRole>
    private var left = ElementRules.textsRead
    private var asked: Set<Int> = []

    init(_ tree: ReadTree, _ controls: [FoundElement], telling: Set<ElementRole>) {
        (nodes, self.controls, self.telling) = (tree.nodes, controls, telling)
        headings = nodes.indices.filter { tree.nodes[$0].kind == .heading }
        var ends = nodes.indices.map { $0 + 1 }
        for (place, node) in tree.nodes.enumerated().reversed() {
            if let parent = node.parent { ends[parent] = max(ends[parent], ends[place]) }
        }
        self.ends = ends
    }

    /// The look around the control at `place`.
    func search(_ place: Int, before: Int?, after: Int?) -> Search {
        let done = place..<(nodes[place].role == .row ? place : ends[place])
        return Search(at: place, before: before, after: after, scope: place, next: done.upperBound, done: done)
    }

    /// The next text around the control of `search`, other than its own name; nil when there is no more.
    mutating func next(_ search: inout Search, own: String?, text: (Int) -> String?) -> String? {
        func new(_ words: String?) -> String? {
            words == own ? nil : words.map { String($0.prefix(maxWithin)) }
        }
        while !search.heading {
            if search.next >= ends[search.scope] {
                search.done = search.scope..<ends[search.scope]
                if let parent = nodes[search.scope].parent, search.before.map({ $0 < parent }) ?? true,
                    search.after.map({ $0 >= ends[parent] }) ?? true
                {
                    (search.scope, search.next) = (parent, parent)
                    continue
                }
                search.heading = true
                // A heading of another window says nothing about it.
                var window = search.at
                while let parent = nodes[window].parent { window = parent }
                guard let heading = headings.last(where: { window <= $0 && $0 < search.at }) else { return nil }
                let inside = heading..<ends[heading]
                if let named = inside.first(where: { nodes[$0].name != nil }) { return new(nodes[named].name) }
                return inside.first { nodes[$0].kind == .text }.flatMap { new(says($0, text)) }
            }
            let place = search.next
            if search.done.contains(place) {
                search.next = search.done.upperBound
                continue
            }
            search.next = place + 1
            if let role = nodes[place].role {
                // What is written on a button is its name; a row, and what the control is in, hold more.
                if place != search.scope && role != .row { search.next = ends[place] }
                // A row may have its name from the first text in it.
                let name = nodes[place].control.map { controls[$0].name } ?? nodes[place].name
                if telling.contains(role), let words = new(name) { return words }
            } else {
                let words = nodes[place].kind == .text ? says(place, text) : nodes[place].name
                if let words = new(words) { return words }
            }
        }
        return nil
    }

    /// What the static text at `place` says, asked for once.
    private mutating func says(_ place: Int, _ text: (Int) -> String?) -> String? {
        if nodes[place].name == nil, left > 0, asked.insert(place).inserted {
            left -= 1
            nodes[place].name = ElementRules.name(title: text(place), description: nil, placeholder: nil)
        }
        return nodes[place].name
    }
}
