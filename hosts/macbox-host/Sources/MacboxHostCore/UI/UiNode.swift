import Foundation

/// Mirrors `macbox_core::types::Rect` (crates/macbox-core/src/types.rs:52-57).
public struct Rect: Codable, Sendable, Equatable {
    public var x: Double
    public var y: Double
    public var width: Double
    public var height: Double

    public init(x: Double, y: Double, width: Double, height: Double) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }

    public init(_ r: CGRect) {
        self.init(x: r.origin.x, y: r.origin.y, width: r.size.width, height: r.size.height)
    }

    public static let zero = Rect(x: 0, y: 0, width: 0, height: 0)
    public var cgRect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
    public var center: CGPoint { CGPoint(x: x + width / 2, y: y + height / 2) }
}

/// Mirrors `macbox_core::types::UiNode` (crates/macbox-core/src/types.rs:169-185) 1:1:
/// `{role, label?, identifier?, value?, frame, enabled, visible, children?}`.
/// - `label`, `identifier`, `value` are omitted when absent (serde `skip_serializing_if`).
/// - `children` is omitted when empty; decodes as `[]` when missing.
/// - `enabled`/`visible` are always emitted; decode default `true` (serde `default_true`).
public struct UiNode: Codable, Sendable, Equatable {
    public var role: String
    public var label: String?
    public var identifier: String?
    public var value: String?
    public var frame: Rect
    public var enabled: Bool
    public var visible: Bool
    public var children: [UiNode]

    public init(role: String, label: String? = nil, identifier: String? = nil, value: String? = nil,
                frame: Rect = .zero, enabled: Bool = true, visible: Bool = true, children: [UiNode] = []) {
        self.role = role
        self.label = label
        self.identifier = identifier
        self.value = value
        self.frame = frame
        self.enabled = enabled
        self.visible = visible
        self.children = children
    }

    enum CodingKeys: String, CodingKey {
        case role, label, identifier, value, frame, enabled, visible, children
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        role = try c.decode(String.self, forKey: .role)
        label = try c.decodeIfPresent(String.self, forKey: .label)
        identifier = try c.decodeIfPresent(String.self, forKey: .identifier)
        value = try c.decodeIfPresent(String.self, forKey: .value)
        frame = try c.decode(Rect.self, forKey: .frame)
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
        visible = try c.decodeIfPresent(Bool.self, forKey: .visible) ?? true
        children = try c.decodeIfPresent([UiNode].self, forKey: .children) ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(role, forKey: .role)
        try c.encodeIfPresent(label, forKey: .label)
        try c.encodeIfPresent(identifier, forKey: .identifier)
        try c.encodeIfPresent(value, forKey: .value)
        try c.encode(frame, forKey: .frame)
        try c.encode(enabled, forKey: .enabled)
        try c.encode(visible, forKey: .visible)
        if !children.isEmpty { try c.encode(children, forKey: .children) }
    }

    /// Copy without children (used in query results).
    public var leaf: UiNode {
        var n = self
        n.children = []
        return n
    }
}
