#include "ImageTree.h"

#include <QDir>
#include <QDragEnterEvent>
#include <QDragMoveEvent>
#include <QDropEvent>
#include <QFile>
#include <QApplication>
#include <algorithm>
#include <QMimeData>
#include <QPainter>
#include <QTemporaryDir>
#include <QUrl>

namespace {

// One directory per session, cleaned up when the application exits. Writing
// each drag into the same place keeps the temporary files together and means a
// drag that is cancelled leaves one stale file rather than one per attempt.
QTemporaryDir &dragDir() {
    static QTemporaryDir dir;
    return dir;
}

}  // namespace

ImageTree::ImageTree(QWidget *parent) : QTreeWidget(parent) {
    setDragEnabled(true);
    setDragDropMode(QAbstractItemView::DragOnly);
    setSelectionMode(QAbstractItemView::ExtendedSelection);
    setItemDelegate(new TreeRowDelegate(this));
}

QString ImageTree::emptyHint() {
    return QStringLiteral("Drop Amiga disk images here,\nor use File \u25B8 Open.");
}

void ImageTree::paintEvent(QPaintEvent *event) {
    QTreeWidget::paintEvent(event);
    if (topLevelItemCount() > 0) return;
    // A blank panel says nothing about what to do with it.
    QPainter painter(viewport());
    painter.setPen(palette().color(QPalette::Disabled, QPalette::Text));
    painter.drawText(viewport()->rect(), Qt::AlignCenter, emptyHint());
}

QColor TreeRowDelegate::quiet(const QColor &ink, const QColor &ground) {
    const auto mix = [](int a, int b) { return (a * 55 + b * 45) / 100; };
    return {mix(ink.red(), ground.red()), mix(ink.green(), ground.green()),
            mix(ink.blue(), ground.blue())};
}

void TreeRowDelegate::paint(QPainter *painter, const QStyleOptionViewItem &option,
                            const QModelIndex &index) const {
    const QVariant split = index.data(treerow::RoleNameLength);
    const bool modified = index.data(treerow::RoleModified).toBool();
    const bool protection = index.column() == treerow::ProtectionColumn;
    const QVariantList usage = index.data(treerow::RoleUsage).toList();
    if (!split.isValid() && !modified && !protection && usage.size() != 2) {
        QStyledItemDelegate::paint(painter, option, index);
        return;
    }
    QStyleOptionViewItem opt(option);
    initStyleOption(&opt, index);
    const QString text = opt.text;
    // The style draws the background, selection, icon and focus; the text is
    // drawn here, in its parts.
    opt.text.clear();
    const QWidget *widget = opt.widget;
    QStyle *style = widget ? widget->style() : QApplication::style();
    style->drawControl(QStyle::CE_ItemViewItem, &opt, painter, widget);

    const bool selected = (opt.state & QStyle::State_Selected) != 0;
    const QPalette::ColorGroup group =
        (opt.state & QStyle::State_Enabled) ? QPalette::Normal : QPalette::Disabled;
    const QColor ink = opt.palette.color(group, selected ? QPalette::HighlightedText
                                                         : QPalette::Text);
    const QColor ground = opt.palette.color(group, selected ? QPalette::Highlight
                                                            : QPalette::Base);
    const QColor dim = quiet(ink, ground);
    QRect area = style->subElementRect(QStyle::SE_ItemViewItemText, &opt, widget);
    const int margin = style->pixelMetric(QStyle::PM_FocusFrameHMargin, nullptr, widget) + 1;
    area.adjust(margin, 0, -margin, 0);

    painter->save();
    // A space bar at the row's end: the used part filled, the rest outlined
    // (F-039). The text stops short of it.
    if (usage.size() == 2 && usage.at(1).toULongLong() > 0 &&
        area.width() > treerow::UsageBarWidth * 3) {
        const double used = double(usage.at(0).toULongLong()) /
                            double(usage.at(1).toULongLong());
        const QRect bar(area.right() - treerow::UsageBarWidth, area.center().y() - 3,
                        treerow::UsageBarWidth, 7);
        painter->setPen(dim);
        painter->setBrush(Qt::NoBrush);
        painter->drawRect(bar.adjusted(0, 0, -1, -1));
        const int fill = static_cast<int>((bar.width() - 2) * std::clamp(used, 0.0, 1.0));
        if (fill > 0) {
            painter->fillRect(QRect(bar.left() + 1, bar.top() + 1, fill, bar.height() - 2),
                              selected ? ink : opt.palette.color(group, QPalette::Highlight));
        }
        area.setRight(bar.left() - treerow::UsageBarGap);
    }
    painter->setClipRect(area);
    int x = area.left();
    const auto draw = [&](const QString &piece, const QFont &font, const QColor &colour) {
        painter->setFont(font);
        painter->setPen(colour);
        const QFontMetrics metrics(font);
        const QString shown = metrics.elidedText(piece, Qt::ElideRight, area.right() - x);
        painter->drawText(QRect(x, area.top(), area.right() - x, area.height()),
                          Qt::AlignLeft | Qt::AlignVCenter, shown);
        x += metrics.horizontalAdvance(shown);
    };

    if (protection) {
        // Each flag on its own, so an unset one — a dash — can be dimmed.
        const QFontMetrics metrics(opt.font);
        painter->setFont(opt.font);
        for (const QChar c : text) {
            painter->setPen(c == u'-' ? dim : ink);
            painter->drawText(QRect(x, area.top(), area.right() - x, area.height()),
                              Qt::AlignLeft | Qt::AlignVCenter, QString(c));
            x += metrics.horizontalAdvance(c);
        }
        painter->restore();
        return;
    }
    if (modified) {
        // Unsaved: a mark before the name, in the palette's accent.
        const QColor accent = selected ? ink : opt.palette.color(group, QPalette::Link);
        draw(QStringLiteral("\u25CF "), opt.font, accent);
    }
    const int length = split.isValid() ? split.toInt() : static_cast<int>(text.size());
    draw(text.left(length), opt.font, ink);
    QFont plain = opt.font;
    plain.setBold(false);
    draw(text.mid(length), plain, dim);
    painter->restore();
}

QMimeData *ImageTree::mimeData(const QList<QTreeWidgetItem *> &items) const {
    if (items.isEmpty()) return nullptr;
    auto *mime = new QMimeData;
    // Always, so folders can be dragged within the tree: they carry no file.
    mime->setData(rowsFormat(), QByteArray("1"));
    if (!m_extractor || !dragDir().isValid()) return mime;

    QList<QUrl> urls;
    for (QTreeWidgetItem *item : items) {
        const QByteArray data = m_extractor(item);
        // An empty result means "not a readable file" — a directory, or a
        // damaged entry. Skipping it beats dragging out a zero-byte lie.
        if (data.isEmpty()) continue;

        const QString target = QDir(dragDir().path()).filePath(item->text(0));
        QFile out(target);
        if (!out.open(QIODevice::WriteOnly)) continue;
        out.write(data);
        out.close();
        urls << QUrl::fromLocalFile(target);
    }
    if (!urls.isEmpty()) mime->setUrls(urls);
    return mime;
}

void ImageTree::setAcceptsFiles(bool accept) {
    m_acceptsFiles = accept;
    setAcceptDrops(accept);
    viewport()->setAcceptDrops(accept);
    setDragDropMode(accept ? QAbstractItemView::DragDrop : QAbstractItemView::DragOnly);
    setDropIndicatorShown(accept);
}

bool ImageTree::wouldAccept(const QObject *source, const QMimeData *mime) const {
    if (!m_acceptsFiles || !mime) return false;
    if (source == this) return mime->hasFormat(rowsFormat());
    return mime->hasUrls();
}

void ImageTree::dragEnterEvent(QDragEnterEvent *event) {
    if (!wants(event)) {
        event->ignore();
        return;
    }
    event->setDropAction(Qt::CopyAction);
    event->accept();
}

void ImageTree::dragMoveEvent(QDragMoveEvent *event) {
    if (!wants(event)) {
        event->ignore();
        return;
    }
    event->setDropAction(Qt::CopyAction);
    event->accept();
}

void ImageTree::dropEvent(QDropEvent *event) {
    if (!wants(event)) {
        event->ignore();
        return;
    }
    // Copy, never move: a move would ask the source to delete its file —
    // and from within this tree, would have Qt delete the dragged rows
    // itself, under the window that is about to rebuild them.
    event->setDropAction(Qt::CopyAction);
    event->accept();
    QTreeWidgetItem *target = itemAt(event->position().toPoint());
    if (event->source() == this) {
        emit rowsDropped(target, selectedItems());
        return;
    }
    emit filesDropped(target, event->mimeData()->urls());
}
