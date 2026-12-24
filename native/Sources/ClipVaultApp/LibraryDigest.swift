import Foundation

/// Everything the library page works out from its clips.
struct LibraryDigest {
    /// Most recorded first, so the usual games never need scrolling.
    let games: [(name: String, count: Int)]
    let visibleClips: [ClipRecord]
    /// The clip with the most of your own kills, when one stands out.
    let featured: ClipRecord?
    let months: [ClipMonth]

    init(clips: [ClipRecord], game: String?) {
        games = Dictionary(grouping: clips, by: \.game)
            .map { (name: $0.key, count: $0.value.count) }
            .sorted { ($1.count, $0.name) < ($0.count, $1.name) }
        let visible = game == nil ? clips : clips.filter { $0.game == game }
        visibleClips = visible
        let best = visible.count > 6
            ? visible.max { ($0.playerKills, $0.recordedAt) < ($1.playerKills, $1.recordedAt) } : nil
        featured = best.flatMap { $0.playerKills > 1 ? $0 : nil }
        months = ClipMonth.group(visible)
    }
}

/// Keeps the last digest, so redrawing the page does not sort the whole library again.
final class LibraryDigestCache {
    private var revision: Int?
    private var game: String?
    private var last: LibraryDigest?

    /// `revision` stands for the clips and changes whenever they do.
    func digest(of clips: [ClipRecord], revision: Int, game: String?) -> LibraryDigest {
        if let last, self.revision == revision, self.game == game { return last }
        let digest = LibraryDigest(clips: clips, game: game)
        (self.revision, self.game, last) = (revision, game, digest)
        return digest
    }
}
