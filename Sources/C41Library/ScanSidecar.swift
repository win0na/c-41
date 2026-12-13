import Foundation

#if canImport(FoundationXML)
import FoundationXML
#endif

/// The film fields C-41 keeps beside a scan.
public struct ScanMetadata: Codable, Equatable, Sendable {
    public var filmStock: String
    public var iso: Int?
    public var camera: String
    public var notes: String

    public init(
        filmStock: String = "",
        iso: Int? = nil,
        camera: String = "",
        notes: String = ""
    ) {
        self.filmStock = filmStock
        self.iso = iso
        self.camera = camera
        self.notes = notes
    }
}

/// Read and write an XMP sidecar next to the original file.
public enum ScanSidecar {
    public static func url(for scan: URL) -> URL {
        scan.deletingPathExtension().appendingPathExtension("xmp")
    }

    public static func write(_ metadata: ScanMetadata, beside scan: URL) throws {
        try Data(packet(metadata).utf8)
            .write(to: url(for: scan), options: .atomic)
    }

    public static func read(beside scan: URL) throws -> ScanMetadata? {
        let sidecar = url(for: scan)
        guard FileManager.default.fileExists(atPath: sidecar.path) else {
            return nil
        }
        let parser = XMLParser(data: try Data(contentsOf: sidecar))
        let delegate = Delegate()
        parser.delegate = delegate
        guard parser.parse() else { return nil }
        return delegate.metadata
    }

    private static func packet(_ metadata: ScanMetadata) -> String {
        var attributes = "C41:filmStock=\"\(escape(metadata.filmStock))\""
        if let iso = metadata.iso {
            attributes += " C41:iso=\"\(iso)\""
        }
        attributes += " C41:camera=\"\(escape(metadata.camera))\""
        attributes += " C41:notes=\"\(escape(metadata.notes))\""
        return """
            <x:xmpmeta xmlns:x="adobe:ns:meta/">
             <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
              <rdf:Description xmlns:C41="https://c-41.dev/ns/1.0/"
               \(attributes)/>
             </rdf:RDF>
            </x:xmpmeta>
            """
    }

    private static func escape(_ value: String) -> String {
        value
            .replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
            .replacingOccurrences(of: "\"", with: "&quot;")
    }

    private final class Delegate: NSObject, XMLParserDelegate {
        var metadata: ScanMetadata?

        func parser(
            _ parser: XMLParser,
            didStartElement elementName: String,
            namespaceURI: String?,
            qualifiedName qName: String?,
            attributes: [String: String]
        ) {
            guard elementName == "rdf:Description" || elementName == "Description"
            else { return }
            func value(_ key: String) -> String? {
                attributes["C41:\(key)"] ?? attributes[key]
            }
            var found = ScanMetadata()
            if let filmStock = value("filmStock") { found.filmStock = filmStock }
            if let iso = value("iso") { found.iso = Int(iso) }
            if let camera = value("camera") { found.camera = camera }
            if let notes = value("notes") { found.notes = notes }
            metadata = found
        }
    }
}
