// Headless tests for the GUI (F-004).
//
// A GUI is usually justified as "you have to look at it", which is true of how
// it *feels* and false of what it *shows*. Everything below is a fact the
// window is supposed to display, checked without a display: whether the tree
// matches the disk, whether a Latin-1 name survives to the widget, whether
// selecting a file fills the hex view, whether search reaches every open
// image, whether a drag carries real bytes, and whether an image with no
// volume degrades instead of crashing.
//
// Run under QT_QPA_PLATFORM=offscreen, which needs no X server.

#include "../src/HexView.h"
#include "../src/MapView.h"
#include "../src/SurfaceView.h"
#include "../src/ImageTree.h"
#include "../src/MainWindow.h"
#include "../src/GraphView.h"
#include "../src/SegmentBar.h"
#include "../src/SoundPlayer.h"

#include <QApplication>
#include <QLineEdit>
#include <QMimeData>
#include <QPlainTextEdit>
#include <QFontMetrics>
#include <QTemporaryDir>
#include <QTest>
#include <QSignalSpy>
#include <QClipboard>
#include <QComboBox>
#include <QKeyEvent>
#include <QToolButton>
#include <QRegularExpression>
#include <QItemSelectionModel>
#include <QStatusBar>
#include <QTreeWidgetItemIterator>
#include <QDir>
#include <QTabWidget>
#include <cmath>
#include <cstring>
#include <QLabel>
#include <QFontDatabase>
#include <QHeaderView>
#include <QSettings>
#include <QStandardPaths>
#include <QPushButton>
#include <QCheckBox>
#include <QSpinBox>
#include <QTableWidget>
#include <QElapsedTimer>
#include <QSlider>
#include <QTimer>
#include <QDialog>
#include <array>
#include <QMenu>
#include <QMenuBar>
#include <QScreen>
#include <QScrollBar>
#include <QTextBlock>
#include <QTextBrowser>
#include <QTextLayout>
#include <QTreeWidget>

namespace {

// The tree of open images, and the search results. Both are trees, so they are
// told apart by name rather than by order.
ImageTree *browser(MainWindow &window) {
    return window.findChild<ImageTree *>(QStringLiteral("tree"));
}
ImageTree *results(MainWindow &window) {
    return window.findChild<ImageTree *>(QStringLiteral("results"));
}

// The hex pane and the text pane, told apart by type: `findChildren` does not
// keep creation order once widgets are moved into layouts and tab stacks, so
// "the first preview pane" was never a reliable way to name one. The hex pane
// paints its own lines (IMP-017); the text pane is the one `QPlainTextEdit`
// that is not the Assembly view (F-032).
HexPane *hexPane(MainWindow &window) { return window.findChild<HexPane *>(); }
QPlainTextEdit *textPane(MainWindow &window) {
    for (auto *view : window.findChildren<QPlainTextEdit *>()) {
        if (view->objectName() != QStringLiteral("assembly")) return view;
    }
    return nullptr;
}

// Bring a tab of the main view to the front, as a click on it would. The hex
// and text panes are filled only when their tab is showing (IMP-009), so a
// test reading one must show it first, exactly as a person must.
void bringForward(MainWindow &window, const QString &tab) {
    for (QTabWidget *tabs : window.findChildren<QTabWidget *>()) {
        for (int i = 0; i < tabs->count(); ++i) {
            if (tabs->tabText(i) == tab) tabs->setCurrentIndex(i);
        }
    }
}

// An image is a root in the tree; its files hang beneath it.
QTreeWidgetItem *childNamed(QTreeWidgetItem *parent, const QString &name) {
    for (int i = 0; i < parent->childCount(); ++i) {
        if (parent->child(i)->text(0) == name) return parent->child(i);
    }
    return nullptr;
}

}  // namespace

class TestMainWindow : public QObject {
    Q_OBJECT

private slots:
    void initTestCase();
    void filesDroppedOntoADiskAreCopiedOnInMemory();
    void aRealDropOntoAFolderRowLandsInThatFolder();
    void aDropOnEmptySpaceStillOpensTheImage();
    void aDropThatStartedInTheTreeIsNotCopiedBackIn();
    void savingNeverLandsOnTheOriginal();
    void undoAndRedoRebuildTheTree();
    void closingWithUnsavedEditsAsksFirst();
    void aRefusedCopySaysWhyAndKeepsTheRest();
    void aPartitionOfAHardDiskIsWrittenIntoAndTheDiskRowIsNot();
    void aProgramShowsItsCodeInTheAssemblyView();
    void theViewsBesideTheListingFollowTheCode();
    void theSegmentBarDrawsTheProgramAndGoesWhereItIsClicked();
    void aPlaceTakesANameAndALineAComment();
    void theListingIsSomethingToMoveAboutIn();
    void aFunctionAndTheProgramDrawAsGraphs();
    void oneDropIsOneUndo();
    void saveOnAnOpenedDiskAsksThenKeepsTheOriginal();
    void aDiskMadeHereSavesWithoutAskingOrBackup();
    void aFileThatIsNotAProgramSaysWhyAndCanBeDecodedAnyway();
    void preferencesReadInWordsInTheDecodedView();
    void anIconIsDrawnTwiceAsTallAsWideInItsWorkbenchColours();
    void theVolumeListedInItsOwnTableIsMarkedAndCannotBeOpened();
    void entriesAreRenamedAndDeletedAndUndoBringsThemBack();
    void deletedEntriesArePutBackInAnyOrder();
    void aHardLinkIsMadeAndOutlivesItsOriginal();
    void aDiskIsRepairedFromTheDiskMenuAndUndoneInOneStep();
    void rowsDroppedOnAFolderMoveAndAFormatAndWipesUndo();
    void aDiskWhoseFreeBlocksHoldAGameAsksBeforeWriting();
    void aDiskWithNothingToListSaysWhatItIs();
    void aFileTheDecodedViewDoesNotKnowSaysWhatItDoes();
    void aSoundIsConvertedToWhatTheDeviceTakes();
    void aSoundInTheDecodedViewCanBePlayedAndStopped();
    void aModulesInstrumentsCanEachBePlayed();
    void aSongIsConvertedToWhatTheDeviceTakes();
    void filesOnceDataAreNamedInTheTreeAndTheDecodedView();
    void theDiskRowShowsItsBootCodeAndAFolderSaysItHasNone();
    void anImageIsARootWithItsEntriesBeneath();
    void aFileSelectionFillsTheHexView();
    void aDirectoryExpandsLazily();
    void aSecondImageDoesNotDisplaceTheFirst();
    void searchReachesEveryOpenImage();
    void searchReportsThePathAndTheImage();
    void searchMatchesNothingWithoutComplaint();
    void draggingAFileOutCarriesItsBytes();
    void draggingADirectoryCarriesNothing();
    void closingForgetsEveryImage();
    void aHardDiskShowsItsPartitionsAsALevelOfTheTree();
    void aFileInsideAPartitionPreviewsAndExtracts();
    void searchCoversEveryPartitionNotJustTheFirst();
    void anImageIsNamedFromTheDatasetAsItOpens();
    void withNoDatasetAnImageIsSimplyUnnamed();
    void theFixedColumnsShowTheirWholeContents();
    void anImageWithNoVolumeDoesNotCrash();
    void anUnreadableFileIsRejectedNotFatal();
    void nullBytesAreDimmedInTheHexFieldAndNowhereElse();
    void theDimColourFollowsTheTheme();
    void aDiskIsReadOnlyAsFarAsItIsShown();
    void aDiskPastTheOldCapIsShownWhole();
    void copyingAWholeHardDiskIsCutAndSaysSo();
    void theRegionTintIsPainted();
    void linesOfDifferentColoursStayInColumn();
    void aDragHeldPastTheBottomScrollsAndKeepsSelecting();
    void aDragAcrossLinesSelectsOnlyTheFieldItStartedIn();
    void aDragInTheAsciiFieldStaysInTheAsciiField();
    void aDragThatStraysIntoAnotherFieldKeepsGoingInItsOwn();
    void copyingGivesBackExactlyWhatWasHighlighted();
    void wholeLinesCanStillBeCopiedWhenThatIsWhatIsWanted();
    void selectingTheDiskRowShowsTheWholeDisk();
    void theWholeDiskViewTintsItsRegionsAndAFileViewDoesNot();
    void theLegendNamesOnlyTheRegionsTheDiskHas();
    void scrollingIntoAFileMarksItsRowWithoutSelectingIt();
    void scrollingOutOfAFileUnmarksIt();
    void aScrollQtDoesNotAnnounceIsStillFollowed();
    void theFollowStopsWhenAFileIsShown();
    void extractingEverythingIsOfferedOnlyWithADiskToExtract();
    void thereIsADiskMenuOfferedOnlyWithADiskOpen();
    void theSurfaceViewIsOfferedOnlyWhenTheContainerKnows();
    void lostFilesComeBackGradedByWhatConfirmsThem();
    void whatCannotBeConfirmedIsNeverWritten();
    void theSurfaceTellsItsFourStatesApart();
    void theMapColoursFilesAndKeepsEmptySpaceVisible();
    void theMapShowsTheDiskAndClickingACellGoesToIt();
    void selectingAFilePicksOutItsBlocksOnTheMap();
    void aFileSelectedFirstStillHasItsDisksMap();
    void theMapShowsDamageAndCountsBesideIt();
    void aPartitionedDisksMapShowsItsPartitions();
    void timingOpenAndExpand();
    void timingShowDeleted();
    void aPartitionIsShownAndMappedOnItsOwn();
    void aPartitionsLostFilesAreItsOwnAndGoBack();
    void thePartitionTableShowsTheDiskWholeAndEditsIt();
    void entriesMoveAndAPartitionIsWipedInsideIt();
    void aPartitionADECannotReadIsFormattedFromTheWindow();
    void theTreeSaysMoreAtAGlance();
    void theTreeSortsChoosesColumnsAndMarksLinks();
    void theTreeBadgesHealthAndBarsSpace();
    void infoFilesShowTheirOwnIconsAsTheyComeIntoView();
    void commentsShowInTheirColumnAndTooltip();
    void deletedFilesShowInTheirFoldersAndGoBack();
    void theSearchMarksMatchesInTheTreeAsItIsTyped();
    void eachRowSaysWhatItIs();
    void newDiskIsOfferedAndItsTypesComeFromTheEngine();
    void newDiskMakesAPartitionedHardDisk();
    void newDiskSaysWhyAPartitionPlanIsNotADisk();
    void aPartitionTableIsEditedFromTheWindow();
    void partitionsAreAddedAndReformattedThroughTheirDialogs();
    void aPartitionGrowsWithItsFilesFromTheWindow();
    void aPartitionGoesOutToAHardfileAndBackIn();
    void partitionsOfLargerBlocksAreMadeFromTheWindow();
    void aFileThatIsNotADiskImageIsDeclinedRatherThanShown();
    void thereIsAHelpMenuWithAnAboutBox();
    void theAboutBoxTakesItsVersionFromTheEngine();
    void theSearchBoxCanSearchContentsInsteadOfNames();
    void aRefusedPatternSaysWhyRatherThanFindingNothing();
    void clickingAContentHitGoesToItInTheWholeDiskView();
    void theHexPaneIsGivenTheRoomADumpLineNeeds();
    void theDefaultSizeFitsADumpLineWhereTheScreenAllows();
    void selectingHexMarksTheCharactersThoseBytesSpell();
    void selectingCharactersMarksTheirHex();
    void theMarkIsWeakerThanTheSelectionSoTheCopiedFieldIsObvious();

private:
    QTemporaryDir m_dir;
    QString m_image;
    QString m_device;
    QString m_lost;
};

// The fixture comes from the engine's own generator, built by CMake before
// these run: the GUI is tested against the same images everything else is,
// not against a hand-rolled one. Generating it here instead would mean
// shelling out to cargo mid-test, which contends on the build lock.
void TestMainWindow::initTestCase() {
    // Remembered choices — the tree's columns — go to a test location, never
    // the person's own settings.
    QStandardPaths::setTestModeEnabled(true);
    QVERIFY(m_dir.isValid());
    m_image = QStringLiteral(ADE_TEST_IMAGE);
    QVERIFY2(QFile::exists(m_image), qPrintable(m_image));
    m_device = QStringLiteral(ADE_TEST_DEVICE);
    QVERIFY2(QFile::exists(m_device), qPrintable(m_device));
    m_lost = QStringLiteral(ADE_TEST_LOST);
    QVERIFY2(QFile::exists(m_lost), qPrintable(m_lost));
}

void TestMainWindow::anImageIsARootWithItsEntriesBeneath() {
    MainWindow window;
    window.openImage(m_image);

    auto *tree = browser(window);
    QVERIFY(tree);
    QCOMPARE(tree->topLevelItemCount(), 1);
    QTreeWidgetItem *root = tree->topLevelItem(0);
    // The image row spans: an image has no size, datestamp or protection
    // bits, so it says what it does have — the file, the container, the
    // volume — rather than borrowing a file's columns.
    QVERIFY(root->isFirstColumnSpanned());
    QVERIFY(root->text(0).startsWith(QFileInfo(m_image).fileName()));
    QVERIFY(root->text(0).contains(QStringLiteral("ADF")));
    QVERIFY(root->text(1).isEmpty());
    QCOMPARE(root->childCount(), 3);  // startup, data.bin, Tools

    QStringList names;
    for (int i = 0; i < root->childCount(); ++i) names << root->child(i)->text(0);
    names.sort();
    QCOMPARE(names, QStringList({QStringLiteral("Tools"), QStringLiteral("data.bin"),
                                 QStringLiteral("startup")}));
}

void TestMainWindow::aFileSelectionFillsTheHexView() {
    MainWindow window;
    window.openImage(m_image);
    auto *tree = browser(window);
    QVERIFY(tree);

    QTreeWidgetItem *startup = childNamed(tree->topLevelItem(0), QStringLiteral("startup"));
    QVERIFY(startup);
    tree->setCurrentItem(startup);

    QVERIFY(hexPane(window) && textPane(window));
    // The hex view is the tab in front, so it is filled; the text view is
    // not showing, so it waits (IMP-009) — and fills the moment it is shown.
    QVERIFY2(!hexPane(window)->isEmpty(), "the showing pane is filled");
    QVERIFY2(textPane(window)->toPlainText().isEmpty(), "the hidden pane is not built");
    bringForward(window, QStringLiteral("Text"));
    QVERIFY2(textPane(window)->toPlainText().contains(
                 QStringLiteral("hello from a generated fixture")),
             "selecting a file should show its contents");
}

void TestMainWindow::aDirectoryExpandsLazily() {
    // The tree only reads a directory when it is opened; walking a whole disk
    // up front is wasted work on an image the user only glances at.
    MainWindow window;
    window.openImage(m_image);
    auto *tree = browser(window);
    QVERIFY(tree);

    QTreeWidgetItem *tools = childNamed(tree->topLevelItem(0), QStringLiteral("Tools"));
    QVERIFY(tools);
    QCOMPARE(tools->childCount(), 0);  // not yet read
    tools->setExpanded(true);
    // The fixture's Tools directory is empty, so this proves the expansion ran
    // without error rather than that it found anything.
    QVERIFY(tools->data(0, Qt::UserRole + 3).toBool());
}

void TestMainWindow::aSecondImageDoesNotDisplaceTheFirst() {
    // Opening used to mean replacing. It cannot, now: search across images is
    // only meaningful if more than one can be open at a time.
    const QString copy = m_dir.filePath(QStringLiteral("second.adf"));
    QVERIFY(QFile::copy(m_image, copy));

    MainWindow window;
    window.openImage(m_image);
    window.openImage(copy);

    QCOMPARE(window.imageCount(), size_t{2});
    auto *tree = browser(window);
    QVERIFY(tree);
    QCOMPARE(tree->topLevelItemCount(), 2);
    // In the order they were opened, not in alphabetical order: sorting the
    // whole tree would shuffle the images themselves, and "which did I open
    // second" is a question the window should not answer wrongly.
    QVERIFY(tree->topLevelItem(0)->text(0).startsWith(QFileInfo(m_image).fileName()));
    QVERIFY(tree->topLevelItem(1)->text(0).startsWith(QStringLiteral("second.adf")));
    QCOMPARE(tree->topLevelItem(0)->childCount(), 3);
    QCOMPARE(tree->topLevelItem(1)->childCount(), 3);
}

void TestMainWindow::searchReachesEveryOpenImage() {
    const QString copy = m_dir.filePath(QStringLiteral("also.adf"));
    QVERIFY(QFile::copy(m_image, copy));

    MainWindow window;
    window.openImage(m_image);
    window.openImage(copy);

    auto *query = window.findChild<QLineEdit *>();
    QVERIFY(query);
    query->setText(QStringLiteral("startup"));
    QMetaObject::invokeMethod(query, "returnPressed");

    auto *found = results(window);
    QVERIFY(found);
    // Both copies hold it, and both are open, so both must be reported —
    // searching only the selected image would find one.
    QCOMPARE(found->topLevelItemCount(), 2);
    QStringList images;
    for (int i = 0; i < found->topLevelItemCount(); ++i) {
        QCOMPARE(found->topLevelItem(i)->text(0), QStringLiteral("startup"));
        images << found->topLevelItem(i)->text(2);
    }
    images.sort();
    QCOMPARE(images, QStringList({QStringLiteral("also.adf"),
                                  QFileInfo(m_image).fileName()}));
}

void TestMainWindow::searchReportsThePathAndTheImage() {
    // A bare name is not enough to act on: the same name occurs on many disks
    // and in many drawers, so a result says where it lives.
    MainWindow window;
    window.openImage(m_image);

    auto *query = window.findChild<QLineEdit *>();
    QVERIFY(query);
    query->setText(QStringLiteral("data"));
    QMetaObject::invokeMethod(query, "returnPressed");

    auto *found = results(window);
    QVERIFY(found);
    QCOMPARE(found->topLevelItemCount(), 1);
    QCOMPARE(found->topLevelItem(0)->text(0), QStringLiteral("data.bin"));
    // Paths are relative to the volume root, as everywhere else in ADE.
    QCOMPARE(found->topLevelItem(0)->text(1), QStringLiteral("data.bin"));
    QCOMPARE(found->topLevelItem(0)->text(2), QFileInfo(m_image).fileName());

    // And a result is as usable as a tree row: selecting one previews it.
    auto *tree = browser(window);
    tree->setCurrentItem(childNamed(tree->topLevelItem(0), QStringLiteral("startup")));
    found->setCurrentItem(found->topLevelItem(0));
    bringForward(window, QStringLiteral("Hex"));
    QVERIFY(!hexPane(window)->isEmpty());
    // Taking the selection means taking it: a row left highlighted in the
    // tree would read as the thing being previewed, and it is not.
    QVERIFY(tree->selectedItems().isEmpty());
    QCOMPARE(found->selectedItems().size(), 1);

    // And back the other way.
    tree->setCurrentItem(childNamed(tree->topLevelItem(0), QStringLiteral("startup")));
    QVERIFY(found->selectedItems().isEmpty());
    QCOMPARE(tree->selectedItems().size(), 1);
}

void TestMainWindow::searchMatchesNothingWithoutComplaint() {
    MainWindow window;
    window.openImage(m_image);

    auto *query = window.findChild<QLineEdit *>();
    QVERIFY(query);
    query->setText(QStringLiteral("no-such-file-anywhere"));
    QMetaObject::invokeMethod(query, "returnPressed");

    auto *found = results(window);
    QVERIFY(found);
    QCOMPARE(found->topLevelItemCount(), 0);
}

void TestMainWindow::draggingAFileOutCarriesItsBytes() {
    // Dragging to a file manager means offering a URL, which means the bytes
    // must already be on disk. This checks the file is really written, not
    // just that a URL was produced.
    MainWindow window;
    window.openImage(m_image);
    auto *tree = browser(window);
    QVERIFY(tree);

    QTreeWidgetItem *startup = childNamed(tree->topLevelItem(0), QStringLiteral("startup"));
    QVERIFY(startup);

    QScopedPointer<QMimeData> mime(tree->mimeData({startup}));
    QVERIFY(mime);
    QCOMPARE(mime->urls().size(), 1);

    const QString dragged = mime->urls().first().toLocalFile();
    QVERIFY2(QFile::exists(dragged), qPrintable(dragged));
    QCOMPARE(QFileInfo(dragged).fileName(), QStringLiteral("startup"));

    QFile out(dragged);
    QVERIFY(out.open(QIODevice::ReadOnly));
    QVERIFY(out.readAll().contains("hello from a generated fixture"));
}

void TestMainWindow::draggingADirectoryCarriesNothing() {
    // A directory has no bytes to hand over. Writing a zero-byte file named
    // after it would be worse than refusing — so the drag offers a file
    // manager no file, only the marker that lets it be moved within the tree.
    MainWindow window;
    window.openImage(m_image);
    auto *tree = browser(window);
    QVERIFY(tree);

    QTreeWidgetItem *tools = childNamed(tree->topLevelItem(0), QStringLiteral("Tools"));
    QVERIFY(tools);
    QScopedPointer<QMimeData> mime(tree->mimeData({tools}));
    QVERIFY(mime);
    QVERIFY(!mime->hasUrls());
    QVERIFY(mime->hasFormat(ImageTree::rowsFormat()));
}

void TestMainWindow::closingForgetsEveryImage() {
    MainWindow window;
    window.openImage(m_image);
    window.openImage(m_image);
    QCOMPARE(window.imageCount(), size_t{2});

    window.closeAll();
    QCOMPARE(window.imageCount(), size_t{0});
    QCOMPARE(browser(window)->topLevelItemCount(), 0);
    QCOMPARE(results(window)->topLevelItemCount(), 0);

    // Searching with nothing open is a no-op, not a crash.
    auto *query = window.findChild<QLineEdit *>();
    QVERIFY(query);
    query->setText(QStringLiteral("startup"));
    QMetaObject::invokeMethod(query, "returnPressed");
    QCOMPARE(results(window)->topLevelItemCount(), 0);
}

void TestMainWindow::anImageWithNoVolumeDoesNotCrash() {
    // A quarter of real images are not AmigaDOS disks. The window must show
    // the container and the reason, not fall over.
    const QString empty = m_dir.filePath(QStringLiteral("empty.adf"));
    QFile file(empty);
    QVERIFY(file.open(QIODevice::WriteOnly));
    file.write(QByteArray(901120, '\0'));
    file.close();

    MainWindow window;
    window.openImage(empty);
    auto *tree = browser(window);
    QVERIFY(tree);
    QCOMPARE(tree->topLevelItemCount(), 1);
    QCOMPARE(tree->topLevelItem(0)->childCount(), 0);
    // The row still says what the file is and why nothing is under it.
    QVERIFY(tree->topLevelItem(0)->text(0).contains(QStringLiteral("empty.adf")));
    QVERIFY(tree->topLevelItem(0)->text(0).split(QStringLiteral("   ")).size() >= 3);

    // And searching it finds nothing rather than failing.
    auto *query = window.findChild<QLineEdit *>();
    QVERIFY(query);
    query->setText(QStringLiteral("anything"));
    QMetaObject::invokeMethod(query, "returnPressed");
    QCOMPARE(results(window)->topLevelItemCount(), 0);
}

void TestMainWindow::anUnreadableFileIsRejectedNotFatal() {
    MainWindow window;
    // The failure is observable because the window reports it rather than
    // raising its own dialog — a modal box here would block this test forever,
    // which is how the design came to be this way.
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });

    window.openImage(m_dir.filePath(QStringLiteral("nope.adf")));
    auto *tree = browser(window);
    QVERIFY(tree);
    QCOMPARE(tree->topLevelItemCount(), 0);
    QCOMPARE(errors.size(), 1);
    QVERIFY(errors.first().contains(QStringLiteral("could not read")));

    // And the window still works afterwards.
    window.openImage(m_image);
    QCOMPARE(tree->topLevelItemCount(), 1);
    QCOMPARE(tree->topLevelItem(0)->childCount(), 3);
    QCOMPARE(errors.size(), 1);
}

void TestMainWindow::aHardDiskShowsItsPartitionsAsALevelOfTheTree() {
    // A device holds no volume of its own — every volume is inside a
    // partition. Showing the disk's files directly would mean choosing one
    // partition silently, and showing nothing would call a sound disk empty.
    MainWindow window;
    window.openImage(m_device);
    auto *tree = browser(window);
    QVERIFY(tree);
    QCOMPARE(tree->topLevelItemCount(), 1);

    QTreeWidgetItem *root = tree->topLevelItem(0);
    QCOMPARE(root->childCount(), 2);
    QVERIFY(root->child(0)->text(0).startsWith(QStringLiteral("DH0")));
    QVERIFY(root->child(1)->text(0).startsWith(QStringLiteral("DH1")));
    // Each partition row says what it is, spanning the columns for the same
    // reason an image row does: a partition has no size or protection bits.
    QVERIFY(root->child(0)->isFirstColumnSpanned());
    QVERIFY(root->child(0)->text(0).contains(QStringLiteral("bootable")));
    QVERIFY(!root->child(1)->text(0).contains(QStringLiteral("bootable")));

    // And the files are under the partition that holds them.
    QVERIFY(childNamed(root->child(0), QStringLiteral("startup-sequence")));
    QVERIFY(childNamed(root->child(0), QStringLiteral("Tools")));
    QVERIFY(childNamed(root->child(1), QStringLiteral("data.bin")));
    QVERIFY2(!childNamed(root->child(1), QStringLiteral("startup-sequence")),
             "a partition must not show another partition's files");
}

void TestMainWindow::aFileInsideAPartitionPreviewsAndExtracts() {
    // The block numbers inside two partitions overlap, so reading one with the
    // other's volume would silently return the wrong file rather than fail.
    MainWindow window;
    window.openImage(m_device);
    auto *tree = browser(window);
    QVERIFY(tree);
    QTreeWidgetItem *root = tree->topLevelItem(0);

    QTreeWidgetItem *startup =
        childNamed(root->child(0), QStringLiteral("startup-sequence"));
    QVERIFY(startup);
    tree->setCurrentItem(startup);

    bringForward(window, QStringLiteral("Text"));
    QVERIFY2(textPane(window)->toPlainText().contains(QStringLiteral("hello from DH0")),
             "a file inside a partition should preview");

    // And drag out, which reads it a second way.
    QScopedPointer<QMimeData> mime(tree->mimeData({startup}));
    QVERIFY(mime);
    QCOMPARE(mime->urls().size(), 1);
    QFile out(mime->urls().first().toLocalFile());
    QVERIFY(out.open(QIODevice::ReadOnly));
    QVERIFY(out.readAll().contains("hello from DH0"));
}

void TestMainWindow::searchCoversEveryPartitionNotJustTheFirst() {
    MainWindow window;
    window.openImage(m_device);

    auto *query = window.findChild<QLineEdit *>();
    QVERIFY(query);
    // `readme` exists in **both** partitions. Searching only the first volume
    // — which is what a device did before partitions existed here — finds one
    // of the two and looks perfectly successful.
    query->setText(QStringLiteral("readme"));
    QMetaObject::invokeMethod(query, "returnPressed");

    auto *found = results(window);
    QVERIFY(found);
    QCOMPARE(found->topLevelItemCount(), 2);
    QStringList where;
    for (int i = 0; i < found->topLevelItemCount(); ++i) {
        QCOMPARE(found->topLevelItem(i)->text(0), QStringLiteral("readme"));
        where << found->topLevelItem(i)->text(2);
    }
    QVERIFY2(where.filter(QStringLiteral("DH0")).size() > 0, "DH0 should be searched");
    QVERIFY2(where.filter(QStringLiteral("DH1")).size() > 0, "DH1 should be searched too");
    // The result says which partition, not merely which file: the same name
    // occurs in more than one volume of one disk.
    QVERIFY(where.first().contains(QStringLiteral("—")));

    // And selecting each gives the file from *that* partition. The two share a
    // name and a path, so nothing but the partition tells them apart.
    bringForward(window, QStringLiteral("Text"));
    QStringList shown;
    for (int i = 0; i < 2; ++i) {
        found->setCurrentItem(found->topLevelItem(i));
        shown << textPane(window)->toPlainText();
    }
    QVERIFY2(shown[0] != shown[1], "two files of one name must read differently");
    QVERIFY(shown.filter(QStringLiteral("this is DH0")).size() == 1);
    QVERIFY(shown.filter(QStringLiteral("this is DH1")).size() == 1);
}

void TestMainWindow::anImageIsNamedFromTheDatasetAsItOpens() {
    // F-013's clause where it pays: the dataset loads once for the session and
    // every image opened afterwards arrives already named. The window reads
    // $ADE_DATFILES, and CMake generates a dataset matching the fixture —
    // computing the CRC32 here would reimplement the thing under test.
    const QString datfiles = QStringLiteral(ADE_TEST_DATFILES);
    QVERIFY2(QFile::exists(datfiles + QStringLiteral("/fixture.dat")), qPrintable(datfiles));

    qputenv("ADE_DATFILES", datfiles.toUtf8());
    MainWindow window;
    window.openImage(m_image);
    qunsetenv("ADE_DATFILES");

    auto *tree = browser(window);
    QVERIFY(tree);
    QCOMPARE(tree->topLevelItemCount(), 1);
    QVERIFY2(tree->topLevelItem(0)->toolTip(0).contains(QStringLiteral("A Named Disk.adf")),
             qPrintable(tree->topLevelItem(0)->toolTip(0)));
}

void TestMainWindow::withNoDatasetAnImageIsSimplyUnnamed() {
    // The ordinary case, and it must cost nothing: no dataset configured, no
    // identification, no complaint.
    qunsetenv("ADE_DATFILES");
    MainWindow window;
    window.openImage(m_image);
    auto *tree = browser(window);
    QVERIFY(tree);
    QVERIFY(!tree->topLevelItem(0)->toolTip(0).contains(QStringLiteral("A Named Disk.adf")));
}

void TestMainWindow::theFixedColumnsShowTheirWholeContents() {
    // Two things at once, and the second is why this is the guard.
    //
    // Left to stretch, the Modified column truncated to "1990-09-20 17:..." —
    // the one part of a timestamp nobody can infer. So the widths are set from
    // the *widest value each column can hold*, measured once.
    //
    // The obvious way to do that is `QHeaderView::ResizeToContents`, which is
    // quadratic: Qt re-measures every row in the tree on every insertion, and
    // expanding 3,827 rows took 35.6 seconds against 0.25 (IMP-008). This test
    // catches its return deterministically, where a timing test cannot: that
    // mode sizes to the content actually present, and a fixture's short names
    // and small sizes are narrower than the widest value the column must fit.
    // Checked by reintroducing it — this fails, and a timing assertion at
    // fixture scale does not.
    MainWindow window;
    window.openImage(m_image);
    auto *tree = browser(window);
    QVERIFY(tree);

    const QFontMetrics metrics(tree->font());
    QVERIFY2(tree->columnWidth(2) >= metrics.horizontalAdvance(QStringLiteral("1990-09-20 17:10:20")),
             "a full datestamp must fit");
    QVERIFY2(tree->columnWidth(3) >= metrics.horizontalAdvance(QStringLiteral("hsparwed")),
             "all eight protection flags must fit");
    QVERIFY2(tree->columnWidth(1) >= metrics.horizontalAdvance(QStringLiteral("999999999")),
             "the largest size on a floppy must fit");
}

// The hex field's zero bytes are dimmed so real data stands out from padding
// (the Atari Disk Engine does the same). Two things can go wrong and neither
// is visible in a screenshot: dimming the wrong columns, and dimming nothing.
void TestMainWindow::nullBytesAreDimmedInTheHexFieldAndNowhereElse() {
    HexPane pane;

    // A line whose offset is all zeros, whose first byte is zero, whose ASCII
    // column contains the literal characters `00`, and which also holds a
    // non-zero byte. Every trap in one line.
    QByteArray data(16, '\x41');
    data[0] = '\x00';
    data[1] = '0';
    data[2] = '0';
    pane.setBytes(data);

    QList<int> dimmed;
    for (const auto &mark : pane.marksOn(0)) {
        if (mark.kind == HexPane::Mark::Dim) dimmed.append(mark.column);
    }

    // The one null byte is dimmed, and it is the only thing that is.
    QCOMPARE(dimmed, QList<int>{hexview::columnOf(0)});

    // Which means, specifically:
    const QString text = pane.lineText(0);
    QVERIFY2(text.startsWith(QStringLiteral("00000000  00 30 30 41")), qPrintable(text));
    QVERIFY2(!dimmed.contains(0), "the offset column is mostly zeros; dimming it "
                                  "would dim every line rather than the data");
    QVERIFY2(!dimmed.contains(text.indexOf(QStringLiteral("|"))),
             "the ASCII column can hold the characters 00 from the file itself");
    QVERIFY2(!dimmed.contains(hexview::columnOf(1)),
             "byte 1 is the character '0', which is 0x30 and not a null");
}

void TestMainWindow::theDimColourFollowsTheTheme() {
    // Dim means "between the text and the background", not a fixed grey: a
    // hardcoded light-theme grey is invisible on a dark one. Checked at both
    // ends rather than by naming a colour, so the blend can be retuned without
    // rewriting the test.
    QPalette light;
    light.setColor(QPalette::Text, Qt::black);
    light.setColor(QPalette::Base, Qt::white);
    const QColor dimLight = HexPane::dimColour(light);
    QVERIFY(dimLight.lightness() > QColor(Qt::black).lightness());
    QVERIFY(dimLight.lightness() < QColor(Qt::white).lightness());

    QPalette dark;
    dark.setColor(QPalette::Text, Qt::white);
    dark.setColor(QPalette::Base, QColor(30, 30, 30));
    const QColor dimDark = HexPane::dimColour(dark);
    QVERIFY2(dimDark.lightness() < dimLight.lightness(),
             "a dark theme's dim must be darker than a light theme's, not the same grey");
    QVERIFY(dimDark.lightness() > QColor(30, 30, 30).lightness());
}

// A hex dump is three columns pretending to be one line of text, and ordinary
// text selection does not know that: dragging down two lines in the hex field
// takes the end of that line's hex, the ASCII column, the next line's offset,
// and only then more hex. These pin the clamping that fixes it.
namespace {

// A pane holding `lines` dump lines of recognisable bytes: line n is n+1
// repeated, so a selection's extent is legible in the copied text.
HexPane *dumpPane(int lines) {
    QByteArray data;
    for (int line = 0; line < lines; ++line) {
        data.append(QByteArray(16, static_cast<char>(line + 1)));
    }
    auto *pane = new HexPane;
    pane->setFont(QFont(QStringLiteral("monospace"), 10));
    pane->setBytes(data);
    pane->resize(700, 300);
    // Shown, so the viewport has its real size and the points below are
    // where a person would click.
    pane->show();
    return pane;
}

// The viewport point at (line, column) of the dump.
QPoint at(HexPane *pane, int line, int column) { return pane->pointOf(line, column); }

// Press at one point, drag to another, release.
void drag(HexPane *pane, QPoint from, QPoint to) {
    // To the viewport, not the frame: a scroll area's mouse events arrive
    // there, and `pointOf` gives viewport coordinates to match.
    QMouseEvent press(QEvent::MouseButtonPress, from, pane->mapToGlobal(from), Qt::LeftButton,
                      Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(pane->viewport(), &press);
    QMouseEvent move(QEvent::MouseMove, to, pane->mapToGlobal(to), Qt::NoButton, Qt::LeftButton,
                     Qt::NoModifier);
    QApplication::sendEvent(pane->viewport(), &move);
    QMouseEvent release(QEvent::MouseButtonRelease, to, pane->mapToGlobal(to), Qt::LeftButton,
                        Qt::NoButton, Qt::NoModifier);
    QApplication::sendEvent(pane->viewport(), &release);
}

}  // namespace

// The pane paints only what is on screen (IMP-017). It was a QPlainTextEdit
// holding the whole dump, and selecting a floppy spent 401 ms laying out
// 56,000 lines for the forty anybody could see.
namespace {

// A source of `size` bytes, each the low byte of its offset, that counts what
// is asked of it.
HexPane::Reader countingReader(quint64 size, quint64 &asked) {
    return [size, &asked](quint64 offset, quint64 length) {
        asked += length;
        QByteArray out;
        for (quint64 at = offset; at < offset + length && at < size; ++at) {
            out.append(static_cast<char>(at & 0xFF));
        }
        return out;
    };
}

}  // namespace

void TestMainWindow::aDiskIsReadOnlyAsFarAsItIsShown() {
    HexPane pane;
    pane.setFont(QFont(QStringLiteral("monospace"), 10));
    pane.resize(700, 300);
    pane.show();
    quint64 asked = 0;
    // A gigabyte: laid out as text this would never finish.
    constexpr quint64 Size = Q_UINT64_C(1) << 30;
    pane.setSource(Size, countingReader(Size, asked));
    QCOMPARE(asked, quint64(0));

    // A paint reads one screenful, not the disk.
    pane.viewport()->grab();
    const quint64 screen =
        static_cast<quint64>(pane.viewport()->height() / QFontMetrics(pane.font()).lineSpacing() +
                             3) *
        hexview::BytesPerLine;
    QVERIFY2(asked > 0 && asked <= screen,
             qPrintable(QStringLiteral("read %1 bytes for a screen of %2 (viewport %3px)")
                            .arg(asked)
                            .arg(screen)
                            .arg(pane.viewport()->height())));

    // And scrolling to the far end reads only what is there.
    asked = 0;
    pane.verticalScrollBar()->setValue(pane.verticalScrollBar()->maximum());
    pane.viewport()->grab();
    QVERIFY2(asked <= screen, qPrintable(QString::number(asked)));
    QVERIFY(pane.lineText(pane.lineCount() - 1).startsWith(QStringLiteral("3ffffff0")));
}

void TestMainWindow::aDiskPastTheOldCapIsShownWhole() {
    // The whole-disk view stopped at 4 MB because layout was slow. It is not
    // any more, so a hard disk is shown to its last byte.
    HexPane pane;
    quint64 asked = 0;
    constexpr quint64 Size = 100u * 1024 * 1024;
    pane.setSource(Size, countingReader(Size, asked));
    QCOMPARE(static_cast<quint64>(pane.lineCount()), Size / hexview::BytesPerLine);
    QVERIFY(pane.lineText(pane.lineCount() - 1).startsWith(QStringLiteral("063ffff0")));
}

void TestMainWindow::copyingAWholeHardDiskIsCutAndSaysSo() {
    // Showing a whole hard disk makes Select All a gigabyte; its dump as text
    // is five. The copy takes the first CopyLimit bytes and says it did.
    HexPane pane;
    quint64 asked = 0;
    constexpr quint64 Size = 100u * 1024 * 1024;
    pane.setSource(Size, countingReader(Size, asked));
    pane.selectField();
    QSignalSpy cut(&pane, &HexPane::copyCut);
    QApplication::clipboard()->clear();
    pane.copyField();

    const QString copied = QApplication::clipboard()->text();
    QCOMPARE(static_cast<quint64>(copied.count(QChar('\n')) + 1),
             HexPane::CopyLimit / hexview::BytesPerLine);
    QVERIFY2(asked <= HexPane::CopyLimit, qPrintable(QString::number(asked)));
    QCOMPARE(cut.size(), 1);
    QCOMPARE(cut.first().at(0).toULongLong(), HexPane::CopyLimit);
    QCOMPARE(cut.first().at(1).toULongLong(), Size);

    // A selection inside the limit is copied whole, and nothing is said.
    pane.selectBytesAt(0);
    pane.copyField();
    QCOMPARE(cut.size(), 1);
}

void TestMainWindow::theRegionTintIsPainted() {
    // The marks are what the paint draws; this checks the paint draws them.
    HexPane pane;
    pane.setFont(QFont(QStringLiteral("monospace"), 10));
    pane.resize(700, 200);
    pane.setBytes(QByteArray(1024, '\x41'));
    pane.setRegions({{0, 512, ADE_REGION_BOOTBLOCK, 0, {}}, {512, 1024, ADE_REGION_FILE, 0, {}}});
    pane.show();
    const QImage shot = pane.viewport()->grab().toImage();

    // The space between the offset and the hex holds no glyph, so the pixel
    // there is the background alone.
    const QPoint spot = pane.pointOf(0, hexview::FieldColumn - 1);
    QCOMPARE(shot.pixelColor(spot * shot.devicePixelRatio()),
             HexPane::regionColour(pane.palette(), ADE_REGION_BOOTBLOCK));
    const QPoint plain = pane.pointOf(512 / hexview::BytesPerLine, hexview::FieldColumn - 1);
    if (plain.y() < pane.viewport()->height()) {
        QCOMPARE(shot.pixelColor(plain * shot.devicePixelRatio()),
                 pane.palette().color(QPalette::Base));
    }
}

void TestMainWindow::linesOfDifferentColoursStayInColumn() {
    // A line is drawn in runs of one colour, and every run is placed on the
    // character grid. Placed on a grid of whole pixels, when the font's
    // advance is fractional, each run started a little off where the text
    // before it ended — so a line of dimmed nulls and a line of data put
    // their `|` several pixels apart. Seen in a screenshot, not by any test.
    HexPane pane;
    pane.setFont(QFont(QStringLiteral("monospace"), 10));
    pane.resize(800, 120);
    QByteArray data(16, '\x00');                  // one dimmed run
    data.append(QByteArray(16, '\x41'));          // one plain run
    for (int i = 0; i < 16; ++i) data.append(static_cast<char>(i % 2 ? 0x00 : 0xff));  // many
    pane.setBytes(data);
    pane.show();
    const QImage shot = pane.viewport()->grab().toImage();
    const qreal ratio = shot.devicePixelRatio();

    // The darkest pixel column of the closing `|` on each line, looked for
    // within that character's own cell — a wider search finds the stroke of
    // an `A` beside it and measures the wrong glyph.
    const int cell = QFontMetrics(pane.font()).horizontalAdvance(QString(10, QChar('0'))) / 10;
    const auto bar = [&](int line) {
        const QPoint start = pane.pointOf(line, hexview::LineLength - 1);
        int best = -1;
        int darkest = 256;
        for (int x = start.x() - 1; x < start.x() - 1 + cell; ++x) {
            int dark = 255;
            for (int dy = -3; dy <= 3; ++dy) {
                dark = qMin(dark, shot.pixelColor(QPoint(x, start.y() + dy) * ratio).lightness());
            }
            if (dark < darkest) {
                darkest = dark;
                best = x;
            }
        }
        return best;
    };
    QCOMPARE(bar(1), bar(0));
    QCOMPARE(bar(2), bar(0));
}

void TestMainWindow::aDragHeldPastTheBottomScrollsAndKeepsSelecting() {
    QScopedPointer<HexPane> pane(dumpPane(200));
    QCOMPARE(pane->verticalScrollBar()->value(), 0);
    const QPoint from = at(pane.data(), 0, hexview::columnOf(0));
    const QPoint below(from.x(), pane->viewport()->height() + 20);
    QMouseEvent press(QEvent::MouseButtonPress, from, pane->mapToGlobal(from), Qt::LeftButton,
                      Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(pane->viewport(), &press);
    QMouseEvent move(QEvent::MouseMove, below, pane->mapToGlobal(below), Qt::NoButton,
                     Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(pane->viewport(), &move);

    // Held still past the edge, it keeps going: the view scrolls and the
    // selection follows it down.
    QTRY_VERIFY_WITH_TIMEOUT(pane->verticalScrollBar()->value() >= 3, 2000);
    QMouseEvent release(QEvent::MouseButtonRelease, below, pane->mapToGlobal(below),
                        Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    QApplication::sendEvent(pane->viewport(), &release);
    const int scrolled = pane->verticalScrollBar()->value();
    const QStringList lines = pane->selectedFieldText().split(QChar('\n'));
    QVERIFY2(lines.size() > 10, qPrintable(QString::number(lines.size())));

    // And stops when released.
    QTest::qWait(200);
    QCOMPARE(pane->verticalScrollBar()->value(), scrolled);
}

void TestMainWindow::aDragAcrossLinesSelectsOnlyTheFieldItStartedIn() {
    QScopedPointer<HexPane> pane(dumpPane(4));
    // From byte 2 of line 0 to byte 5 of line 2, in the hex field.
    drag(pane.data(), at(pane.data(), 0, hexview::columnOf(2)),
         at(pane.data(), 2, hexview::columnOf(5)));

    const QStringList got = pane->selectedFieldText().split(QChar('\n'));
    QCOMPARE(got.size(), 3);
    // Line 0 runs from the byte grabbed to the end of the field; the middle
    // line is whole; the last stops where the pointer did.
    // Bytes 2 through 15: six before the gap that splits the two groups of
    // eight, then the last eight.
    QCOMPARE(got[0], QStringLiteral("01 01 01 01 01 01  01 01 01 01 01 01 01 01"));
    QCOMPARE(got[1], QStringLiteral("02 02 02 02 02 02 02 02  02 02 02 02 02 02 02 02"));
    QCOMPARE(got[2], QStringLiteral("03 03 03 03 03 03"));

    // Nothing from the other two fields came with it.
    const QString all = pane->selectedFieldText();
    QVERIFY2(!all.contains(QChar('|')), "the ASCII column must not be dragged in");
    QVERIFY2(!all.contains(QStringLiteral("00000010")), "nor the next line's offset");
}

void TestMainWindow::aDragInTheAsciiFieldStaysInTheAsciiField() {
    QScopedPointer<HexPane> pane(dumpPane(3));
    drag(pane.data(), at(pane.data(), 0, hexview::AsciiColumn),
         at(pane.data(), 1, hexview::AsciiColumn + 3));

    const QStringList got = pane->selectedFieldText().split(QChar('\n'));
    QCOMPARE(got.size(), 2);
    // 0x01 and 0x02 are unprintable, so the dump shows dots — sixteen of them
    // on the first line, four on the second.
    QCOMPARE(got[0], QString(16, QChar('.')));
    QCOMPARE(got[1], QString(4, QChar('.')));
}

void TestMainWindow::aDragThatStraysIntoAnotherFieldKeepsGoingInItsOwn() {
    // The pointer wandering into the ASCII column must not silently change
    // what is being selected — that is the behaviour being fixed, not a
    // feature to preserve.
    QScopedPointer<HexPane> pane(dumpPane(3));
    drag(pane.data(), at(pane.data(), 0, hexview::columnOf(0)),
         at(pane.data(), 1, hexview::AsciiColumn + 8));

    const QString got = pane->selectedFieldText();
    QVERIFY2(got.startsWith(QStringLiteral("01 01")), qPrintable(got));
    QVERIFY2(!got.contains(QChar('.')), "still hex, not the characters it strayed over");
}

void TestMainWindow::copyingGivesBackExactlyWhatWasHighlighted() {
    QScopedPointer<HexPane> pane(dumpPane(3));
    drag(pane.data(), at(pane.data(), 1, hexview::columnOf(0)),
         at(pane.data(), 1, hexview::columnOf(3)));

    QApplication::clipboard()->clear();
    QKeyEvent copy(QEvent::KeyPress, Qt::Key_C, Qt::ControlModifier);
    QApplication::sendEvent(pane.data(), &copy);
    QCOMPARE(QApplication::clipboard()->text(), QStringLiteral("02 02 02 02"));

    // And a plain click clears it, rather than leaving a one-byte remnant.
    const QPoint spot = at(pane.data(), 0, hexview::columnOf(0));
    drag(pane.data(), spot, spot);
    QVERIFY(pane->selectedFieldText().isEmpty());
}

void TestMainWindow::wholeLinesCanStillBeCopiedWhenThatIsWhatIsWanted() {
    // Clamping the drag removes the only way there was to copy a line as it
    // appears — which is what somebody pasting into a bug report wants — so
    // the context menu keeps it.
    QScopedPointer<HexPane> pane(dumpPane(3));
    drag(pane.data(), at(pane.data(), 0, hexview::columnOf(4)),
         at(pane.data(), 1, hexview::columnOf(4)));

    const QStringList got = pane->selectedLines().split(QChar('\n'));
    QCOMPARE(got.size(), 2);
    QVERIFY2(got[0].startsWith(QStringLiteral("00000000  01 01")), qPrintable(got[0]));
    QVERIFY2(got[0].endsWith(QStringLiteral("|................|")), qPrintable(got[0]));
    QVERIFY2(got[1].startsWith(QStringLiteral("00000010  02 02")), qPrintable(got[1]));
}

// Hex and characters are two readings of the same bytes, and which bytes is
// the question a hex view exists to answer — so a selection in one field marks
// the same bytes in the other.
namespace {

// The selection and its mirror, as (line, mark), over every line.
QList<std::pair<int, HexPane::Mark>> highlights(HexPane *pane) {
    QList<std::pair<int, HexPane::Mark>> out;
    for (int line = 0; line < pane->lineCount(); ++line) {
        for (const auto &mark : pane->marksOn(line)) {
            if (mark.kind == HexPane::Mark::Selection || mark.kind == HexPane::Mark::Mirror) {
                out.append({line, mark});
            }
        }
    }
    return out;
}

// Every highlighted range as (line, first column, last column), in order.
QList<std::tuple<int, int, int>> marks(HexPane *pane) {
    QList<std::tuple<int, int, int>> out;
    for (const auto &[line, mark] : highlights(pane)) {
        out.append({line, mark.column, mark.column + mark.length - 1});
    }
    return out;
}

// Whether any highlight covers exactly that span, and with which background.
bool markedFrom(HexPane *pane, int line, int first, int last, QColor &colour) {
    for (const auto &[at, mark] : highlights(pane)) {
        if (at == line && mark.column == first && mark.column + mark.length - 1 == last) {
            colour = mark.background;
            return true;
        }
    }
    return false;
}

}  // namespace

void TestMainWindow::selectingHexMarksTheCharactersThoseBytesSpell() {
    QScopedPointer<HexPane> pane(dumpPane(3));
    // Bytes 4 through 9 of line 1, in the hex field.
    drag(pane.data(), at(pane.data(), 1, hexview::columnOf(4)),
         at(pane.data(), 1, hexview::columnOf(9)));

    QColor colour;
    QVERIFY2(markedFrom(pane.data(), 1, hexview::AsciiColumn + 4, hexview::AsciiColumn + 9, colour),
             "the same six bytes must be marked in the characters");
    QCOMPARE(colour, HexPane::mirrorColour(pane->palette()));

    // And only there: two ranges on one line, no other line touched.
    QCOMPARE(marks(pane.data()).size(), 2);
}

void TestMainWindow::selectingCharactersMarksTheirHex() {
    QScopedPointer<HexPane> pane(dumpPane(3));
    drag(pane.data(), at(pane.data(), 0, hexview::AsciiColumn + 2),
         at(pane.data(), 1, hexview::AsciiColumn + 5));

    QColor colour;
    // The first line runs from byte 2 to the end of the field; the hex mark
    // has to follow the gap that splits the two groups of eight, which is why
    // this is not simply "start plus three times the count".
    QVERIFY2(markedFrom(pane.data(), 0, hexview::columnOf(2), hexview::columnOf(15) + 1, colour),
             "the first line's hex, from the byte grabbed to the end");
    QVERIFY2(markedFrom(pane.data(), 1, hexview::columnOf(0), hexview::columnOf(5) + 1, colour),
             "the last line's hex, stopping where the pointer did");

    // What is copied is still only the characters.
    QVERIFY2(!pane->selectedFieldText().contains(QChar('0')),
             "marking hex must not put hex on the clipboard");
}

void TestMainWindow::theMarkIsWeakerThanTheSelectionSoTheCopiedFieldIsObvious() {
    // Painted alike, both fields would look equally selected and nothing on
    // screen would say which one Ctrl+C copies — a worse ambiguity than the
    // one being fixed.
    QScopedPointer<HexPane> pane(dumpPane(2));
    QPalette p = pane->palette();
    p.setColor(QPalette::Base, Qt::white);
    p.setColor(QPalette::Highlight, QColor(53, 132, 228));
    pane->setPalette(p);

    const QColor selected = p.color(QPalette::Highlight);
    const QColor marked = HexPane::mirrorColour(p);
    QVERIFY2(marked != selected, "the two must be distinguishable");
    QVERIFY2(marked.lightness() > selected.lightness(),
             "against a light background the mark is the paler of the two");
    QVERIFY2(marked != p.color(QPalette::Base), "but still visible against the page");

    // The selection keeps the highlighted-text colour; the mark leaves the
    // text alone, so a dimmed null stays dimmed under it.
    drag(pane.data(), at(pane.data(), 0, hexview::columnOf(0)),
         at(pane.data(), 0, hexview::columnOf(3)));
    const auto all = highlights(pane.data());
    QVERIFY(!all.isEmpty());
    for (const auto &[line, mark] : all) {
        const bool isMark = mark.kind == HexPane::Mark::Mirror;
        QCOMPARE(mark.background == marked, isMark);
        QCOMPARE(mark.foreground.isValid(), !isMark);
    }
}

// The window used to open at a hardcoded 1100x700 with an even split, giving
// the hex pane about 550 pixels for a line of 78 monospaced characters — so
// the characters column was cut off on the first disk anybody opened.
//
// Neither test names a pixel width. The fixed font is whatever the desktop
// calls fixed-width and is a different size on two machines: measured here a
// line wants 563px offscreen and 609px on the development display, so a test
// written around 1100x700 passes in CI and fails on the desk.
namespace {

// The pane, and what one dump line measures in its font.
QPair<HexPane *, int> hexPaneOf(MainWindow &window) {
    auto *hex = window.findChild<HexPane *>(QStringLiteral("hex"));
    if (!hex) return {nullptr, 0};
    const QFontMetrics metrics(hex->font());
    return {hex, metrics.horizontalAdvance(QString(hexview::LineLength, QChar('0')))};
}

// Open the fixture and select a file, so the pane holds a real dump.
bool showADump(MainWindow &window, const QString &image) {
    window.show();
    window.openImage(image);
    auto *tree = browser(window);
    if (!tree || tree->topLevelItemCount() == 0) return false;
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("startup"));
    if (!file) return false;
    tree->setCurrentItem(file);
    QApplication::processEvents();
    return true;
}

}  // namespace

void TestMainWindow::theHexPaneIsGivenTheRoomADumpLineNeeds() {
    // Given a window with room to spare, the split must spend it on the pane
    // that has a content width. This is the half that was wrong: an even split
    // gave the tree more than it could use and the dump less than it needed.
    MainWindow window;
    const auto [hex, line] = hexPaneOf(window);
    QVERIFY(hex);
    window.resize(line + 700, 700);
    QVERIFY(showADump(window, m_image));

    QVERIFY2(hex->viewport()->width() >= line,
             qPrintable(QStringLiteral("a dump line needs %1px, the pane has %2px")
                            .arg(line)
                            .arg(hex->viewport()->width())));
    QVERIFY2(!hex->horizontalScrollBar()->isVisible(),
             "no horizontal scrollbar on a freshly opened disk");
}

void TestMainWindow::theDefaultSizeFitsADumpLineWhereTheScreenAllows() {
    // And the window must ask for that room itself, without being resized —
    // which is the actual complaint. Skipped rather than failed on a display
    // too small to hold a dump line beside a usable tree: the offscreen
    // platform reports 800x800, where no split of the width fits.
    MainWindow window;
    const auto [hex, line] = hexPaneOf(window);
    QVERIFY(hex);
    const QScreen *screen = QGuiApplication::primaryScreen();
    QVERIFY(screen);
    if (screen->availableGeometry().width() < line + 400) {
        QSKIP("this screen cannot hold a dump line beside a usable tree");
    }
    QVERIFY(showADump(window, m_image));

    QVERIFY2(hex->viewport()->width() >= line,
             qPrintable(QStringLiteral("at its own default size of %1px wide, a dump line needs "
                                       "%2px and the pane has %3px")
                            .arg(window.width())
                            .arg(line)
                            .arg(hex->viewport()->width())));
}

// Selecting the image row shows the whole disk, with its regions tinted (F-022).
// A file view can never reach the bootblock, the rootblock, the bitmap, or the
// space no directory entry points at — which on a damaged disk is where the
// interesting part is.
namespace {

// Open the fixture and select the image's own row.
MainWindow *diskWindow(const QString &image) {
    auto *window = new MainWindow;
    window->resize(1200, 700);
    window->show();
    window->openImage(image);
    auto *tree = browser(*window);
    if (tree && tree->topLevelItemCount() > 0) tree->setCurrentItem(tree->topLevelItem(0));
    QApplication::processEvents();
    return window;
}

// The region wash painted under the line holding `offset`.
QColor tintAt(HexPane *hex, int offset) {
    for (const auto &mark : hex->marksOn(offset / hexview::BytesPerLine)) {
        if (mark.kind == HexPane::Mark::Tint) return mark.background;
    }
    return {};
}

}  // namespace

void TestMainWindow::selectingTheDiskRowShowsTheWholeDisk() {
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *hex = window->findChild<HexPane *>(QStringLiteral("hex"));
    QVERIFY(hex);

    // Not a file: the first line is the disk's own byte 0, which is `DOS`.
    const QString text = hex->lineText(0);
    QVERIFY2(text.startsWith(QStringLiteral("00000000  44 4f 53")), qPrintable(text.left(40)));

    // And it is the whole disk, not a preview of the first block.
    QCOMPARE(hex->lineCount(), 901120 / hexview::BytesPerLine);
}

void TestMainWindow::theWholeDiskViewTintsItsRegionsAndAFileViewDoesNot() {
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *hex = window->findChild<HexPane *>(QStringLiteral("hex"));
    QVERIFY(hex);

    const QColor boot = tintAt(hex, 0);
    QVERIFY2(boot.isValid(), "the bootblock is tinted");
    QCOMPARE(boot, HexPane::regionColour(hex->palette(), ADE_REGION_BOOTBLOCK));

    // A DD floppy's rootblock is block 880, and it is a different colour.
    const QColor root = tintAt(hex, 880 * 512);
    QVERIFY2(root.isValid(), "the rootblock is tinted");
    QVERIFY2(root != boot, "and not the same colour as the bootblock");

    // Files are deliberately not tinted: they are most of a disk, and
    // colouring everything is the same as colouring nothing.
    QVERIFY(!HexPane::regionColour(hex->palette(), ADE_REGION_FILE).isValid());

    // Selecting a file afterwards clears the map. A leftover would colour the
    // file's bytes by where some other view's offsets fell — the worst kind of
    // wrong, because it looks deliberate.
    auto *tree = browser(*window);
    // Expanded first. A row inside a collapsed parent is a row nobody can
    // click, and selecting one emits no `itemSelectionChanged` — which made
    // this look like the window failing to clear its map, when it was the test
    // driving an interaction the interface cannot produce.
    tree->expandItem(tree->topLevelItem(0));
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("startup"));
    QVERIFY(file);
    // Selected explicitly, not just made current. The window listens for
    // `itemSelectionChanged` and reads `selectedItems()`, and plain
    // `setCurrentItem` was observed to move the current row without moving the
    // selection — after which the window redrew the row that was still
    // selected, which is the disk, and looked like a failure to clear.
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY2(!tintAt(hex, 0).isValid(), "a file's own bytes are one region, so none is shown");
}

void TestMainWindow::theLegendNamesOnlyTheRegionsTheDiskHas() {
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *legend = window->findChild<QLabel *>(QStringLiteral("legend"));
    QVERIFY(legend);
    QVERIFY2(legend->isVisible(), "a colour nobody can name is decoration");

    // Named from the engine, not from strings written in Qt — the GUI knows
    // nothing about Amiga filesystems, and a legend written here would be the
    // first thing to drift from --format=json.
    for (int region : {ADE_REGION_BOOTBLOCK, ADE_REGION_ROOTBLOCK, ADE_REGION_FILE}) {
        const QString name = QString::fromUtf8(ade_region_name(static_cast<AdeRegion>(region)));
        QVERIFY2(legend->text().contains(name), qPrintable(name));
    }

    // Hidden again for a file, where there is nothing to explain.
    auto *tree = browser(*window);
    // Expanded first. A row inside a collapsed parent is a row nobody can
    // click, and selecting one emits no `itemSelectionChanged` — which made
    // this look like the window failing to clear its map, when it was the test
    // driving an interaction the interface cannot produce.
    tree->expandItem(tree->topLevelItem(0));
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("startup"));
    QVERIFY(file);
    // Selected explicitly, not just made current. The window listens for
    // `itemSelectionChanged` and reads `selectedItems()`, and plain
    // `setCurrentItem` was observed to move the current row without moving the
    // selection — after which the window redrew the row that was still
    // selected, which is the disk, and looked like a failure to clear.
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY(!legend->isVisible());
}

// Scrolling the whole disk says which file is on screen (F-022).
namespace {

// Scroll the hex pane so `offset` is the top line.
void scrollTo(MainWindow &window, quint64 offset) {
    auto *hex = window.findChild<HexPane *>(QStringLiteral("hex"));
    hex->verticalScrollBar()->setValue(static_cast<int>(offset / hexview::BytesPerLine));
    QApplication::processEvents();
}

// The marked row, if any: the one shown in bold that is not an image's own
// header row (those are bold already, to separate the disks from their files).
QTreeWidgetItem *markedRow(MainWindow &window) {
    auto *tree = browser(window);
    for (QTreeWidgetItemIterator it(tree); *it; ++it) {
        if ((*it)->font(0).bold() && (*it)->data(0, tree::RoleBlock).isValid()) return *it;
    }
    return nullptr;
}

QString status(MainWindow &window) {
    auto *bar = window.findChild<QStatusBar *>();
    return bar ? bar->currentMessage() : QString{};
}

}  // namespace

void TestMainWindow::scrollingIntoAFileMarksItsRowWithoutSelectingIt() {
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *tree = browser(*window);
    tree->expandItem(tree->topLevelItem(0));

    // `data.bin` is the fixture's larger file, so it occupies a run of blocks
    // rather than a single one — the map says where.
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("data.bin"));
    QVERIFY(file);
    const quint32 block = file->data(0, tree::RoleBlock).toUInt();
    scrollTo(*window, static_cast<quint64>(block) * 512);

    QCOMPARE(markedRow(*window), file);
    QVERIFY2(status(*window).contains(QStringLiteral("data.bin")), qPrintable(status(*window)));

    // **The mark is not a selection.** Selection is what chose the whole-disk
    // view, so following the scroll with it would replace the very view being
    // scrolled — the feature would undo itself on the first wheel click.
    QCOMPARE(tree->selectedItems().size(), 1);
    QCOMPARE(tree->selectedItems().first(), tree->topLevelItem(0));
    auto *hex = window->findChild<HexPane *>(QStringLiteral("hex"));
    QCOMPARE(hex->lineCount(), 901120 / hexview::BytesPerLine);
}

void TestMainWindow::scrollingOutOfAFileUnmarksIt() {
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *tree = browser(*window);
    tree->expandItem(tree->topLevelItem(0));
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("data.bin"));
    QVERIFY(file);

    scrollTo(*window, static_cast<quint64>(file->data(0, tree::RoleBlock).toUInt()) * 512);
    QVERIFY(markedRow(*window));

    // Back to the bootblock, which no file owns.
    scrollTo(*window, 0);
    QVERIFY2(!markedRow(*window), "a mark left behind names the wrong file");
    QVERIFY2(status(*window).contains(QStringLiteral("bootblock")), qPrintable(status(*window)));
}

void TestMainWindow::aScrollQtDoesNotAnnounceIsStillFollowed() {
    // Qt does not reliably say when the view moved. Measured on the real
    // display: a click in the scrollbar trough scrolled the pane from line 0
    // to line 37 — the painted text proves it moved — while emitting
    // `valueChanged` zero times and calling `scrollContentsBy` zero times. The
    // wheel and a drag of the handle both notify, so the gap reads as the
    // feature working right up until somebody pages down.
    //
    // Blocking the signals here reproduces that shape without depending on a
    // synthetic click: the view moves and nothing announces it.
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *tree = browser(*window);
    tree->expandItem(tree->topLevelItem(0));
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("data.bin"));
    QVERIFY(file);
    auto *hex = window->findChild<HexPane *>(QStringLiteral("hex"));

    const int line = static_cast<int>(file->data(0, tree::RoleBlock).toUInt()) * 512 /
                     hexview::BytesPerLine;
    {
        const QSignalBlocker silence(hex->verticalScrollBar());
        hex->verticalScrollBar()->setValue(line);
    }
    QVERIFY2(!markedRow(*window), "nothing announced the scroll, so nothing has run yet");

    QTRY_COMPARE_WITH_TIMEOUT(markedRow(*window), file, 2000);
    QVERIFY(status(*window).contains(QStringLiteral("data.bin")));
}

void TestMainWindow::theFollowStopsWhenAFileIsShown() {
    // The poll exists for the whole-disk view and must not outlive it: a file's
    // own bytes are one file, and a timer still walking the tree over a
    // document that has nothing to do with the disk map is waste at best.
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *tree = browser(*window);
    tree->expandItem(tree->topLevelItem(0));
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("data.bin"));
    QVERIFY(file);
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();

    auto *hex = window->findChild<HexPane *>(QStringLiteral("hex"));
    const QString before = status(*window);
    {
        const QSignalBlocker silence(hex->verticalScrollBar());
        hex->verticalScrollBar()->setValue(hex->verticalScrollBar()->maximum());
    }
    QTest::qWait(400);
    QCOMPARE(status(*window), before);
    QVERIFY(!markedRow(*window));
}

void TestMainWindow::thereIsAHelpMenuWithAnAboutBox() {
    MainWindow window;
    QMenu *help = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (top->text().contains(QStringLiteral("Help"))) help = top->menu();
    }
    QVERIFY2(help, "the menu bar has a Help menu");

    QStringList items;
    for (QAction *item : help->actions()) items << item->text();
    QCOMPARE(items.size(), 1);
    QVERIFY2(items.first().contains(QStringLiteral("About")), qPrintable(items.first()));

    // Deliberately only About. The manual will join it; nothing stands in for
    // it in the meantime, because a menu item that is greyed out or opens an
    // apology is a promise the window has already broken.
}

void TestMainWindow::theAboutBoxTakesItsVersionFromTheEngine() {
    // Not from a string written in Qt, which can disagree with the library it
    // was built against — and the About box is the one place people go to find
    // out exactly what they are running.
    const QString engine = QString::fromUtf8(ade_version());
    QVERIFY(!engine.isEmpty());
    QVERIFY2(MainWindow::aboutTitle().contains(engine), qPrintable(MainWindow::aboutTitle()));

    // And the licence claim, which NOTICE also makes: if D-009 ever brings
    // xDMS in, this line has to change with it.
    QVERIFY(MainWindow::aboutDetail().contains(QStringLiteral("Apache License 2.0")));
    QVERIFY(MainWindow::aboutDetail().contains(QStringLiteral("no third-party code")));
}

// Content search in the window (F-021 through the ABI).
namespace {

// Run a search in the given mode and return the results tree.
ImageTree *runSearch(MainWindow &window, int mode, const QString &query) {
    auto *box = window.findChild<QComboBox *>(QStringLiteral("mode"));
    auto *field = window.findChild<QLineEdit *>();
    box->setCurrentIndex(mode);
    field->setText(query);
    emit field->returnPressed();
    QApplication::processEvents();
    return results(window);
}

}  // namespace

void TestMainWindow::theSearchBoxCanSearchContentsInsteadOfNames() {
    MainWindow window;
    window.resize(1200, 700);
    window.show();
    window.openImage(m_image);

    // Names first, which is what the box has always done.
    ImageTree *found = runSearch(window, 0, QStringLiteral("startup"));
    QVERIFY(found->topLevelItemCount() > 0);
    QCOMPARE(found->headerItem()->text(0), QStringLiteral("Name"));

    // Then contents: the same box, a different question, and columns that suit
    // the answer — an offset and what part of the disk it landed in.
    found = runSearch(window, 1, QStringLiteral("DOS"));
    QCOMPARE(found->headerItem()->text(0), QStringLiteral("Offset"));
    QVERIFY2(found->topLevelItemCount() > 0, "every AmigaDOS disk says DOS in its bootblock");

    // The first hit is block 0, and it is named as the bootblock rather than
    // as unallocated space.
    QCOMPARE(found->topLevelItem(0)->text(0), QStringLiteral("0"));
    QVERIFY2(found->topLevelItem(0)->text(1).contains(QStringLiteral("bootblock")),
             qPrintable(found->topLevelItem(0)->text(1)));

    // Contents reaches what names cannot: the bootblock is in no file.
    QVERIFY(status(window).contains(QStringLiteral("match")));
}

void TestMainWindow::aRefusedPatternSaysWhyRatherThanFindingNothing() {
    // "The pattern was refused" and "the pattern is not on this disk" are
    // different answers. Reporting the first as `0 matches` would have someone
    // conclude their disk is clean when nothing was ever searched — the same
    // distinction the command line draws with exit 2 against exit 1.
    MainWindow window;
    window.resize(1200, 700);
    window.show();
    window.openImage(m_image);

    ImageTree *found = runSearch(window, 1, QStringLiteral("0x601"));
    QCOMPARE(found->topLevelItemCount(), 0);
    QVERIFY2(status(window).contains(QStringLiteral("Cannot search")), qPrintable(status(window)));
    QVERIFY2(status(window).contains(QStringLiteral("hex digits")), qPrintable(status(window)));

    // Against a pattern that is fine and simply is not there.
    found = runSearch(window, 1, QStringLiteral("zzzznotonthisdisk"));
    QCOMPARE(found->topLevelItemCount(), 0);
    QVERIFY2(status(window).contains(QStringLiteral("0 matches")), qPrintable(status(window)));
    QVERIFY(!status(window).contains(QStringLiteral("Cannot search")));
}

void TestMainWindow::clickingAContentHitGoesToItInTheWholeDiskView() {
    // A list of offsets you cannot go to is half a feature.
    MainWindow window;
    window.resize(1200, 700);
    window.show();
    window.openImage(m_image);
    ImageTree *found = runSearch(window, 1, QStringLiteral("hello from a generated fixture"));
    QVERIFY2(found->topLevelItemCount() > 0, "the fixture's own file contents");

    const quint64 offset = found->topLevelItem(0)->text(0).toULongLong();
    QVERIFY(offset > 0);
    found->setCurrentItem(found->topLevelItem(0), 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();

    auto *hex = window.findChild<HexPane *>(QStringLiteral("hex"));
    QVERIFY(hex);
    // The whole disk, not the file: the hit is an offset into the image.
    QCOMPARE(hex->lineCount(), 901120 / hexview::BytesPerLine);

    // Scrolled so the hit is on screen, with a few lines of lead — a match on
    // the very first visible line reads as the top of the view rather than as
    // a result.
    const int hitLine = static_cast<int>(offset / hexview::BytesPerLine);
    const int top = hex->verticalScrollBar()->value();
    QVERIFY2(top <= hitLine && hitLine - top <= 6,
             qPrintable(QStringLiteral("hit on line %1, view at %2").arg(hitLine).arg(top)));

    // And the hit itself is highlighted, so it can be picked out of the line.
    QVERIFY(hex->hasSelection());
}

// Extract everything to a folder (F-024).
//
// What the extraction *does* is tested in the engine (`src/api/tests/unpack.rs`)
// and across the ABI (`bridge/tests/abi.rs`), where the names, the skipping and
// the never-overwriting all live. The window's own share is the menu item and
// when it is offered — its action opens a folder chooser, which cannot be
// driven headlessly, and reaching past it into the window to re-test the
// engine would be duplicate coverage bought with a leaky accessor.
void TestMainWindow::extractingEverythingIsOfferedOnlyWithADiskToExtract() {
    MainWindow window;
    QAction *all = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("File"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("all files"))) all = item;
        }
    }
    QVERIFY2(all, "File holds an Extract all files... item");
    QVERIFY2(!all->isEnabled(), "with no disk open there is nothing to extract");

    window.openImage(m_image);
    auto *tree = browser(window);
    QVERIFY(tree && tree->topLevelItemCount() > 0);
    tree->setCurrentItem(tree->topLevelItem(0), 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY2(all->isEnabled(), "with a disk selected it is offered");

    // And a file row still offers it: extracting everything takes the disk the
    // row belongs to, not the row.
    tree->expandItem(tree->topLevelItem(0));
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("startup"));
    QVERIFY(file);
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY(all->isEnabled());

    window.closeAll();
    QApplication::processEvents();
    QVERIFY2(!all->isEnabled(), "and closing the disks takes it away again");
}

// Making a disk from the window (F-019, F-025).
//
// The action opens a modal dialog and then a file chooser, neither of which
// can be driven headlessly, and what happens after them is tested across the
// ABI (`bridge/tests/abi.rs`) and in C. The window's own share is offering the
// item at all and not inventing a list of filesystems.
void TestMainWindow::newDiskIsOfferedAndItsTypesComeFromTheEngine() {
    MainWindow window;
    QAction *neu = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("File"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("New disk"))) neu = item;
        }
    }
    QVERIFY2(neu, "File holds a New disk... item");
    QVERIFY2(neu->isEnabled(), "and it needs no disk open to be useful");
    QCOMPARE(neu->shortcut(), QKeySequence(QKeySequence::New));

    // The window must not hold its own list of filesystems: two front ends
    // deciding separately which disks exist is two chances to disagree with
    // the engine. Six, because D-013 defers LNFS.
    QCOMPARE(ade_create_type_count(), size_t(6));
    for (size_t i = 0; i < ade_create_type_count(); ++i) {
        QVERIFY(*ade_create_type_name(i) != '\0');
        QVERIFY(*ade_create_type_label(i) != '\0');
    }
}

namespace {

// Fill in New disk as a person would — once it is open, since it is modal —
// with a hard disk of `megabytes`, partitioned into `rows` (drive, size,
// filesystem code, volume), and press OK. Saves a picture of the dialog to
// `$ADE_GUI_SHOTS` when that is set, for looking at the layout.
void fillNewDisk(MainWindow &window, int megabytes,
                 const QList<std::array<QString, 4>> &rows, uint32_t blockSize = 512) {
    QTimer::singleShot(0, &window, [megabytes, rows, blockSize] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        auto *shape = dialog->findChild<QComboBox *>(QStringLiteral("newDiskShape"));
        shape->setCurrentIndex(shape->findData(ADE_DISK_HARD));
        dialog->findChild<QSpinBox *>(QStringLiteral("newDiskMegabytes"))->setValue(megabytes);
        auto *partitioned = dialog->findChild<QCheckBox *>(QStringLiteral("newDiskPartitioned"));
        QVERIFY(partitioned->isEnabled());
        partitioned->setChecked(true);
        auto *table = dialog->findChild<QTableWidget *>(QStringLiteral("newDiskPartitions"));
        auto *add = dialog->findChild<QPushButton *>(QStringLiteral("newDiskAddPartition"));
        QCOMPARE(table->rowCount(), 1);
        while (table->rowCount() < rows.size()) add->click();
        for (int row = 0; row < rows.size(); ++row) {
            table->item(row, 0)->setText(rows[row][0]);
            table->item(row, 1)->setText(rows[row][1]);
            auto *fs = qobject_cast<QComboBox *>(table->cellWidget(row, 2));
            fs->setCurrentIndex(fs->findData(rows[row][2]));
            table->item(row, 3)->setText(rows[row][3]);
        }
        auto *blocks = dialog->findChild<QComboBox *>(QStringLiteral("newDiskBlockSize"));
        QCOMPARE(blocks->currentData().toUInt(), 512u);
        blocks->setCurrentIndex(blocks->findData(blockSize));
        QCOMPARE(blocks->currentData().toUInt(), blockSize);
        const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
        if (!shots.isEmpty()) dialog->grab().save(shots + QStringLiteral("/new-disk.png"));
        dialog->accept();
    });
}

// File ▸ New disk..., as a person reaches it.
// The Disk menu's item called `text`, looking into its submenus too.
QAction *diskAction(MainWindow &window, const QString &text) {
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        QList<QMenu *> menus{top->menu()};
        while (!menus.isEmpty()) {
            for (QAction *item : menus.takeFirst()->actions()) {
                if (item->menu()) menus << item->menu();
                if (item->text().remove(QLatin1Char('&')).startsWith(text)) return item;
            }
        }
    }
    return nullptr;
}

// A hard disk of `megabytes` with one partition, DH0, of `first` MB, made
// through the ABI into the test's folder.
QString partitionedDisk(const QTemporaryDir &dir, const QString &name, uint32_t megabytes,
                        uint32_t first) {
    const QString path = dir.filePath(name);
    const AdePartitionSpec dh0{"DH0", first, nullptr, nullptr};
    if (ade_create_partitioned(path.toLocal8Bit().constData(), megabytes, &dh0, 1, nullptr,
                               nullptr) != ADE_OK) {
        return {};
    }
    return path;
}

// Select a row as a click does.
void select(MainWindow &window, QTreeWidgetItem *item) {
    auto *tree = browser(window);
    tree->selectionModel()->select(tree->indexFromItem(item), QItemSelectionModel::ClearAndSelect);
}

QAction *newDiskAction(MainWindow &window) {
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("File"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("New disk"))) return item;
        }
    }
    return nullptr;
}

}  // namespace

void TestMainWindow::newDiskMakesAPartitionedHardDisk() {
    // F-038: the window makes what `ade create --partition` makes, through
    // ade_create_partitioned, and opens it with its partitions in the tree.
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    const QString path = m_dir.filePath(QStringLiteral("partitioned.hdf"));
    QString suggested;
    window.setNewDiskPathChooser([&](const QString &name) {
        suggested = name;
        return path;
    });
    fillNewDisk(window, 12,
                {{QStringLiteral("DH0"), QStringLiteral("4"), QStringLiteral("ffs-intl"),
                  QStringLiteral("Boot")},
                 {QStringLiteral("DH1"), QStringLiteral("rest"), QStringLiteral("ofs"),
                  QString()}});
    newDiskAction(window)->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QCOMPARE(suggested, QStringLiteral("Hard disk.hdf"));
    QCOMPARE(QFileInfo(path).size(), qint64(12) * 1024 * 1024);

    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QVERIFY(root);
    QCOMPARE(root->childCount(), 2);
    QVERIFY(root->child(0)->text(0).startsWith(QStringLiteral("DH0")));
    QVERIFY(root->child(0)->text(0).contains(QStringLiteral("\"Boot\"")));
    QVERIFY(root->child(0)->text(0).contains(QStringLiteral("bootable")));
    QVERIFY(root->child(1)->text(0).contains(QStringLiteral("\"DH1\"")));

    // And it is a disk to work on: a folder goes into DH1.
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0)->child(1), QStringLiteral("Docs")));
    QVERIFY(childNamed(browser(window)->topLevelItem(0)->child(1), QStringLiteral("Docs")));
}

void TestMainWindow::newDiskSaysWhyAPartitionPlanIsNotADisk() {
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    const QString path = m_dir.filePath(QStringLiteral("not-a-disk.hdf"));
    window.setNewDiskPathChooser([&](const QString &) { return path; });
    fillNewDisk(window, 8,
                {{QStringLiteral("DH0"), QStringLiteral("rest"), QStringLiteral("ffs"), QString()},
                 {QStringLiteral("DH1"), QStringLiteral("2"), QStringLiteral("ffs"), QString()}});
    newDiskAction(window)->trigger();
    QCOMPARE(errors.size(), 1);
    QVERIFY2(errors.first().contains(QStringLiteral("only the last partition")),
             qPrintable(errors.first()));
    QVERIFY(!QFileInfo::exists(path));
    QCOMPARE(browser(window)->topLevelItemCount(), 0);
}

void TestMainWindow::aPartitionTableIsEditedFromTheWindow() {
    // F-038: every table edit from the window, on a disk ADE made, each an
    // edit like any other — the rows rebuilt, Undo taking it back.
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    window.setDeleteConfirmation([](const QString &) { return true; });
    const QString path = partitionedDisk(m_dir, QStringLiteral("table.hdf"), 12, 4);
    QVERIFY(!path.isEmpty());
    window.openImage(path);
    auto *tree = browser(window);
    const auto row = [tree](int i) { return tree->topLevelItem(0)->child(i); };
    QCOMPARE(tree->topLevelItem(0)->childCount(), 1);

    QVERIFY(window.addPartition(tree->topLevelItem(0), QStringLiteral("DH1"), 0,
                                QStringLiteral("ofs"), QStringLiteral("Data")));
    QCOMPARE(tree->topLevelItem(0)->childCount(), 2);
    QVERIFY(row(1)->text(0).startsWith(QStringLiteral("DH1")));
    QVERIFY(row(1)->text(0).contains(QStringLiteral("\"Data\"")));
    QVERIFY(!row(1)->text(0).contains(QStringLiteral("bootable")));

    QVERIFY(window.renamePartition(row(1), QStringLiteral("WORK")));
    QVERIFY(row(1)->text(0).startsWith(QStringLiteral("WORK")));
    QVERIFY(window.setPartitionBoot(row(1), true, -2));
    QVERIFY(row(1)->text(0).contains(QStringLiteral("bootable")));
    QVERIFY(window.formatDiskAs(row(1), QStringLiteral("Fast"), QStringLiteral("ffs")));
    QVERIFY(row(1)->text(0).contains(QStringLiteral("\"Fast\"")));
    QVERIFY(window.makeFolder(row(1), QStringLiteral("Docs")));

    QVERIFY(window.deletePartition(row(0)));
    QCOMPARE(tree->topLevelItem(0)->childCount(), 1);
    QVERIFY(row(0)->text(0).startsWith(QStringLiteral("WORK")));
    QVERIFY(childNamed(row(0), QStringLiteral("Docs")));
    QVERIFY(window.undoEdit());
    QCOMPARE(tree->topLevelItem(0)->childCount(), 2);
    QVERIFY(row(0)->text(0).startsWith(QStringLiteral("DH0")));
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));

    // Refused with why: a name taken; a row in no partition.
    QVERIFY(!window.renamePartition(row(1), QStringLiteral("dh0")));
    QVERIFY(errors.last().contains(QStringLiteral("already named")));
    QVERIFY(!window.deletePartition(tree->topLevelItem(0)));
    QVERIFY(errors.last().contains(QStringLiteral("Choose a partition")));
}

void TestMainWindow::partitionsAreAddedAndReformattedThroughTheirDialogs() {
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    const QString path = partitionedDisk(m_dir, QStringLiteral("dialogs.hdf"), 12, 4);
    QVERIFY(!path.isEmpty());
    window.openImage(path);
    auto *tree = browser(window);
    QAction *add = diskAction(window, QStringLiteral("Add partition"));
    QAction *rename = diskAction(window, QStringLiteral("Rename partition"));
    QAction *format = diskAction(window, QStringLiteral("Format"));
    QVERIFY(add && rename && format);

    // Add on the disk's own row; the partition edits only on a partition.
    select(window, tree->topLevelItem(0));
    QVERIFY(add->isEnabled());
    QVERIFY(!rename->isEnabled());

    QTimer::singleShot(0, &window, [] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        auto *drive = dialog->findChild<QLineEdit *>(QStringLiteral("addPartitionDrive"));
        QCOMPARE(drive->text(), QStringLiteral("DH1"));  // the first name not taken
        drive->setText(QStringLiteral("DH7"));
        dialog->findChild<QCheckBox *>(QStringLiteral("addPartitionRest"))->setChecked(false);
        dialog->findChild<QSpinBox *>(QStringLiteral("addPartitionSize"))->setValue(2);
        auto *type = dialog->findChild<QComboBox *>(QStringLiteral("addPartitionType"));
        type->setCurrentIndex(type->findData(QStringLiteral("ofs")));
        dialog->findChild<QLineEdit *>(QStringLiteral("addPartitionVolume"))
            ->setText(QStringLiteral("Small"));
        const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
        if (!shots.isEmpty()) dialog->grab().save(shots + QStringLiteral("/add-partition.png"));
        dialog->accept();
    });
    add->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QTreeWidgetItem *dh7 = tree->topLevelItem(0)->child(1);
    QVERIFY(dh7 && dh7->text(0).startsWith(QStringLiteral("DH7")));
    QVERIFY(dh7->text(0).contains(QStringLiteral("\"Small\"")));
    QVERIFY(dh7->text(0).contains(QStringLiteral("4096 blocks")));

    select(window, dh7);
    QVERIFY(rename->isEnabled() && format->isEnabled());
    QTimer::singleShot(0, &window, [] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        dialog->findChild<QLineEdit *>(QStringLiteral("formatName"))
            ->setText(QStringLiteral("Cached"));
        auto *type = dialog->findChild<QComboBox *>(QStringLiteral("formatType"));
        QCOMPARE(type->currentData().toString(), QString());  // keeps it, by default
        type->setCurrentIndex(type->findData(QStringLiteral("ffs-dc")));
        const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
        if (!shots.isEmpty()) dialog->grab().save(shots + QStringLiteral("/format.png"));
        dialog->accept();
    });
    format->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QVERIFY(tree->topLevelItem(0)->child(1)->text(0).contains(QStringLiteral("\"Cached\"")));
    // Saved, the table says what the window did.
    AdePartition p{};
    QVERIFY(window.saveImageAs(tree->topLevelItem(0), m_dir.filePath(QStringLiteral("dialogs-saved.hdf"))));
    AdeImage *saved =
        ade_image_open(m_dir.filePath(QStringLiteral("dialogs-saved.hdf")).toLocal8Bit().constData(),
                       nullptr, nullptr);
    AdePartitions *table = ade_partitions_open(saved);
    QVERIFY(ade_partitions_entry(table, 1, &p) == ADE_OK);
    QCOMPARE(p.dostype, uint32_t(0x444F5305));
    ade_partitions_free(table);
    ade_image_free(saved);
}

void TestMainWindow::aPartitionGrowsWithItsFilesFromTheWindow() {
    // D-024 part 5: grown into the unused space after it, its files stay.
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    const QString path = partitionedDisk(m_dir, QStringLiteral("grow.hdf"), 16, 4);
    QVERIFY(!path.isEmpty());
    window.openImage(path);
    auto *tree = browser(window);
    const auto dh0 = [tree] { return tree->topLevelItem(0)->child(0); };
    QVERIFY(window.makeFolder(dh0(), QStringLiteral("Kept")));
    QVERIFY(dh0()->text(0).contains(QStringLiteral("8192 blocks")));

    QVERIFY(window.growPartition(dh0(), 10));
    QVERIFY(dh0()->text(0).contains(QStringLiteral("20480 blocks")));
    QVERIFY(childNamed(dh0(), QStringLiteral("Kept")));

    // Through its dialog: all of what is left.
    select(window, dh0());
    QAction *grow = diskAction(window, QStringLiteral("Grow partition"));
    QVERIFY(grow && grow->isEnabled());
    QTimer::singleShot(0, &window, [] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        QVERIFY(dialog->findChild<QCheckBox *>(QStringLiteral("growPartitionAll"))->isChecked());
        const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
        if (!shots.isEmpty()) dialog->grab().save(shots + QStringLiteral("/grow-partition.png"));
        dialog->accept();
    });
    grow->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QVERIFY(dh0()->text(0).contains(QStringLiteral("32704 blocks")));
    QVERIFY(childNamed(dh0(), QStringLiteral("Kept")));

    // Nothing left to grow into: refused, with why.
    QVERIFY(!window.growPartition(dh0(), 0));
    QVERIFY(errors.last().contains(QStringLiteral("no unused cylinders")));
    QVERIFY(window.undoEdit());
    QVERIFY(dh0()->text(0).contains(QStringLiteral("20480 blocks")));
}

void TestMainWindow::aPartitionGoesOutToAHardfileAndBackIn() {
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    QStringList reports;
    QObject::connect(&window, &MainWindow::reported, &window,
                     [&reports](const QString &, const QString &message) { reports << message; });
    const QString path = partitionedDisk(m_dir, QStringLiteral("convert.hdf"), 16, 4);
    QVERIFY(!path.isEmpty());
    window.openImage(path);
    auto *tree = browser(window);
    const auto disk = [tree] { return tree->topLevelItem(0); };
    QVERIFY(window.makeFolder(disk()->child(0), QStringLiteral("Kept")));

    // Out, through the menu: the edit not yet saved goes with it.
    select(window, disk()->child(0));
    QAction *save = diskAction(window, QStringLiteral("Save partition as hardfile"));
    QAction *add = diskAction(window, QStringLiteral("Add partition from hardfile"));
    QAction *wrap = diskAction(window, QStringLiteral("Make a partitioned disk"));
    QVERIFY(save && save->isEnabled());
    QVERIFY(add && add->isEnabled());
    QVERIFY(wrap && !wrap->isEnabled());
    const QString hdz = m_dir.filePath(QStringLiteral("DH0.hdz"));
    QString suggested;
    window.setHardfileSaveChooser([&](const QString &name) {
        suggested = name;
        return hdz;
    });
    save->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QCOMPARE(suggested, QStringLiteral("DH0.hdf"));
    QVERIFY(reports.last().contains(QStringLiteral("drive name (DH0)")));
    QVERIFY(QFileInfo(hdz).size() > 0 && QFileInfo(hdz).size() < 1000000);

    // Again: refused, since it is there.
    save->trigger();
    QCOMPARE(errors.size(), 1);
    QVERIFY(errors.takeLast().contains(QStringLiteral("refusing to overwrite")));

    // Back in, through the menu, under the first free drive name; undoable.
    window.setHardfileOpenChooser([&](const QString &) { return hdz; });
    QTimer::singleShot(0, &window, [] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        auto *drive = dialog->findChild<QLineEdit *>();
        QCOMPARE(drive->text(), QStringLiteral("DH1"));
        const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
        if (!shots.isEmpty()) dialog->grab().save(shots + QStringLiteral("/import.png"));
        dialog->accept();
    });
    add->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QCOMPARE(disk()->childCount(), 2);
    disk()->child(1)->setExpanded(true);
    QVERIFY(childNamed(disk()->child(1), QStringLiteral("Kept")));
    QVERIFY(window.undoEdit());
    QCOMPARE(disk()->childCount(), 1);

    // A row that is in no partition has none to save.
    QVERIFY(!window.exportPartition(disk(), m_dir.filePath(QStringLiteral("no.hdf"))));
    QVERIFY(errors.takeLast().contains(QStringLiteral("Choose a partition")));

    // The volume on its own, made a disk and opened, through the menu.
    window.openImage(hdz);
    auto *lone = tree->topLevelItem(1);
    QVERIFY(lone);
    select(window, lone);
    QVERIFY(wrap->isEnabled());
    QVERIFY(!save->isEnabled());
    QVERIFY(!add->isEnabled());
    const QString made = m_dir.filePath(QStringLiteral("wrapped.hdf"));
    window.setHardfileSaveChooser([&](const QString &name) {
        suggested = name;
        return made;
    });
    QTimer::singleShot(0, &window, [] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        dialog->findChild<QLineEdit *>()->setText(QStringLiteral("WORK"));
        dialog->accept();
    });
    wrap->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QCOMPARE(suggested, QStringLiteral("DH0 partitioned.hdf"));
    auto *device = tree->topLevelItem(2);
    QVERIFY(device);
    QCOMPARE(device->childCount(), 1);
    QVERIFY(device->child(0)->text(0).contains(QStringLiteral("WORK")));
    QVERIFY(reports.last().contains(QStringLiteral("Kickstart")));
}

void TestMainWindow::partitionsOfLargerBlocksAreMadeFromTheWindow() {
    // C-005: New disk makes partitions of 2 KB blocks, Add partition one of
    // 4 KB, and each is a disk to work on, its row counting its own blocks.
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    const QString path = m_dir.filePath(QStringLiteral("larger.hdf"));
    window.setNewDiskPathChooser([&](const QString &) { return path; });
    fillNewDisk(window, 16,
                {{QStringLiteral("DH0"), QStringLiteral("4"), QStringLiteral("ffs-intl"),
                  QStringLiteral("Big")}},
                2048);
    newDiskAction(window)->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    auto *tree = browser(window);
    const auto disk = [tree] { return tree->topLevelItem(0); };
    QVERIFY(disk()->child(0)->text(0).contains(QStringLiteral("2048 blocks of 2048 bytes")));
    QVERIFY(window.makeFolder(disk()->child(0), QStringLiteral("Docs")));

    select(window, disk()->child(0));
    QAction *add = diskAction(window, QStringLiteral("Add partition..."));
    QVERIFY(add && add->isEnabled());
    QTimer::singleShot(0, &window, [] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        QVERIFY(dialog);
        dialog->findChild<QCheckBox *>(QStringLiteral("addPartitionRest"))->setChecked(false);
        dialog->findChild<QSpinBox *>(QStringLiteral("addPartitionSize"))->setValue(4);
        auto *blocks = dialog->findChild<QComboBox *>(QStringLiteral("addPartitionBlockSize"));
        QCOMPARE(blocks->count(), int(ade_create_block_size_count()));
        blocks->setCurrentIndex(blocks->findData(4096u));
        const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
        if (!shots.isEmpty()) dialog->grab().save(shots + QStringLiteral("/add-larger.png"));
        dialog->accept();
    });
    add->trigger();
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QCOMPARE(disk()->childCount(), 2);
    QVERIFY(disk()->child(1)->text(0).contains(QStringLiteral("1024 blocks of 4096 bytes")));
    QVERIFY(window.makeFolder(disk()->child(1), QStringLiteral("More")));
    QVERIFY(childNamed(disk()->child(1), QStringLiteral("More")));

    // A size the engine does not make is refused, with why.
    QVERIFY(!window.addPartition(disk(), QStringLiteral("DH2"), 1, QStringLiteral("ffs"),
                                 QString(), 3000));
    QVERIFY(errors.last().contains(QStringLiteral("3000")));
}

void TestMainWindow::aFileThatIsNotADiskImageIsDeclinedRatherThanShown() {
    // BUG-010, reported from the window: dragging three files out of a disk
    // and dropping them back opened two Amiga executables and a level file as
    // damaged hard disks. Three rows, each explaining nothing.
    //
    // Declining is not the same as declining everything unmountable. A DMS
    // archive is recognised and unreadable, and opening it to say so is the
    // point (IMP-006); an executable is neither.
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });

    // The Amiga hunk magic and nothing else, which is what those files were.
    QByteArray executable(5732, '\0');
    executable[2] = '\x03';
    executable[3] = '\xF3';
    const QString exe = m_dir.filePath(QStringLiteral("program"));
    QFile out(exe);
    QVERIFY(out.open(QIODevice::WriteOnly));
    out.write(executable);
    out.close();

    window.openImage(exe);
    auto *tree = browser(window);
    QVERIFY(tree);
    QCOMPARE(tree->topLevelItemCount(), 0);
    QCOMPARE(errors.size(), 1);
    QVERIFY2(errors.first().contains(QStringLiteral("not a disk image")),
             qPrintable(errors.first()));

    // And a real image still opens, so the check has not become a refusal to
    // open anything.
    window.openImage(m_image);
    QCOMPARE(tree->topLevelItemCount(), 1);
    QCOMPARE(errors.size(), 1);

    // An unformatted floppy-sized file is recognised by its size and opens: it
    // is a disk image that holds no volume, which is a thing worth showing.
    const QString blank = m_dir.filePath(QStringLiteral("blank.adf"));
    QFile empty(blank);
    QVERIFY(empty.open(QIODevice::WriteOnly));
    empty.write(QByteArray(901120, '\0'));
    empty.close();
    window.openImage(blank);
    QCOMPARE(tree->topLevelItemCount(), 2);
    QCOMPARE(errors.size(), 1);
}

// The block map (F-027): a picture of where the space went.
namespace {

/// Contrast ratio, so "visible" is measured rather than asserted by eye.
double contrast(const QColor &a, const QColor &b) {
    const auto channel = [](double c) {
        return c <= 0.03928 ? c / 12.92 : std::pow((c + 0.055) / 1.055, 2.4);
    };
    const auto luminance = [&](const QColor &c) {
        return 0.2126 * channel(c.redF()) + 0.7152 * channel(c.greenF()) +
               0.0722 * channel(c.blueF());
    };
    const double x = luminance(a);
    const double y = luminance(b);
    return (std::max(x, y) + 0.05) / (std::min(x, y) + 0.05);
}

}  // namespace

void TestMainWindow::theMapColoursFilesAndKeepsEmptySpaceVisible() {
    // Two properties, both deliberate and both easy to get wrong.
    // Empty space's floor against the page differs by theme: on a dark page
    // 1.39 still looked like the page itself on screen (BUG-021).
    struct Theme {
        const char *label;
        QColor page;
        double emptyFloor;
    };
    for (const Theme &theme : {Theme{"dark", QColor(36, 36, 36), 1.8},
                               Theme{"light", QColor(255, 255, 255), 1.3}}) {
        const char *label = theme.label;
        const QColor page = theme.page;
        QPalette palette;
        palette.setColor(QPalette::Base, page);

        // Files are coloured *here*, unlike in the hex pane. There the tint
        // sits under text being read, so colouring four fifths of a disk would
        // distinguish nothing; here every cell is a block and leaving files
        // blank would leave the map empty.
        const QColor file = MapView::colourFor(palette, ADE_REGION_FILE);
        QVERIFY2(file.isValid(), label);
        QVERIFY2(!HexPane::regionColour(palette, ADE_REGION_FILE).isValid(),
                 "and the hex pane still leaves them alone");

        // Empty space must recede without disappearing. At the first values it
        // sat at 1.16 against the page, which made "empty" and "off the end of
        // the disk" the same picture.
        const QColor empty = MapView::colourFor(palette, ADE_REGION_UNCLAIMED);
        QVERIFY2(contrast(empty, page) > theme.emptyFloor,
                 qPrintable(QStringLiteral("%1: unclaimed is invisible at %2")
                                .arg(label)
                                .arg(contrast(empty, page))));
        QVERIFY2(contrast(file, page) > 1.8, label);
        QVERIFY2(contrast(file, empty) > 1.45,
                 qPrintable(QStringLiteral("%1: file and empty look alike at %2")
                                .arg(label)
                                .arg(contrast(file, empty))));

        // And every structural region is distinct from every other.
        QList<QColor> seen;
        for (int region : {ADE_REGION_BOOTBLOCK, ADE_REGION_ROOTBLOCK, ADE_REGION_BITMAP,
                           ADE_REGION_DIRECTORY, ADE_REGION_FILE, ADE_REGION_UNCLAIMED}) {
            const QColor c = MapView::colourFor(palette, region);
            for (const QColor &other : seen) QVERIFY2(c != other, label);
            seen << c;
        }
    }
}

void TestMainWindow::theMapShowsTheDiskAndClickingACellGoesToIt() {
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *map = window->findChild<MapView *>(QStringLiteral("map"));
    QVERIFY2(map, "there is a Map tab");
    auto *legend = window->findChild<QLabel *>(QStringLiteral("mapLegend"));
    QVERIFY(legend);
    QVERIFY2(legend->text().contains(QStringLiteral("bootblock")), qPrintable(legend->text()));

    // Clicking the first cell is asking what is in block 0, and the answer is
    // the bytes: the whole-disk view, scrolled there.
    map->resize(400, 400);
    QMouseEvent press(QEvent::MouseButtonPress, QPointF(1, 1), map->mapToGlobal(QPointF(1, 1)),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(map, &press);
    QApplication::processEvents();

    auto *hex = window->findChild<HexPane *>(QStringLiteral("hex"));
    QVERIFY(hex);
    QCOMPARE(hex->verticalScrollBar()->value(), 0);
    QVERIFY2(status(*window).contains(QStringLiteral("bootblock")), qPrintable(status(*window)));
    // And it brought the hex view to the front, rather than scrolling a tab
    // nobody is looking at.
    auto *tabs = window->findChild<QTabWidget *>();
    QVERIFY(tabs);
    QCOMPARE(tabs->tabText(tabs->currentIndex()), QStringLiteral("Hex"));
}

namespace {
QString blankDisk(const QTemporaryDir &dir, const QString &name);
void writeFile(const QString &path, const QByteArray &data);
QByteArray program();
}  // namespace

// Reported from the window: open a disk, click a file, then Map — empty,
// until the disk's own row had been clicked once. And with two disks open,
// a file was picked out on whichever disk's map was up.
void TestMainWindow::aFileSelectedFirstStillHasItsDisksMap() {
    QTemporaryDir dir;
    const QString other = blankDisk(dir, QStringLiteral("other.adf"));
    MainWindow window;
    window.resize(1200, 700);
    window.show();
    window.openImage(m_image);
    window.openImage(other);
    auto *map = window.findChild<MapView *>(QStringLiteral("map"));
    auto *legend = window.findChild<QLabel *>(QStringLiteral("mapLegend"));
    QVERIFY(map && legend);
    map->resize(400, 400);
    auto *tree = browser(window);
    QTreeWidgetItem *first = tree->topLevelItem(0);
    tree->expandItem(first);
    QTreeWidgetItem *file = childNamed(first, QStringLiteral("data.bin"));
    QVERIFY(file);

    // A file first, no disk row ever selected: its disk's map, file picked out.
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY2(!legend->isHidden() && legend->text().contains(QStringLiteral("bootblock")),
             qPrintable(legend->text()));
    const QImage picked = map->grab().toImage();

    // The other disk's row shows its map; back to the file, its own again.
    tree->setCurrentItem(tree->topLevelItem(1), 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    const QImage blank = map->grab().toImage();
    QVERIFY2(blank != picked, "the other disk's map is another picture");
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QCOMPARE(map->grab().toImage(), picked);
}

// An icon and a word for what each file is, from its contents.
void TestMainWindow::eachRowSaysWhatItIs() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("Hello"));
    writeFile(host, program());
    MainWindow window;
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Hello"));
    QVERIFY(row);
    QVERIFY(!row->icon(0).isNull());
    QVERIFY2(row->toolTip(0).contains(QStringLiteral("a program")), qPrintable(row->toolTip(0)));
    QVERIFY(browser(window)->alternatingRowColors());
}

// The Atari engine's FAT map showed orphaned, cross-linked and bad clusters;
// ADE's shows what its health report finds, hatched over the regions.
void TestMainWindow::theMapShowsDamageAndCountsBesideIt() {
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *legend = window->findChild<QLabel *>(QStringLiteral("mapLegend"));
    QVERIFY(legend);
    QVERIFY2(legend->text().contains(QStringLiteral("blocks used")),
             qPrintable(legend->text()));

    MapView map;
    map.resize(300, 300);
    map.setMap({HexRegion{0, 1760 * 512, ADE_REGION_FILE, 0, {}}}, 1760, 512);
    const QColor file = map.grab().toImage().pixelColor(1, 1);
    map.setDamage({{0, ADE_DAMAGE_ORPHANED}});
    const QImage after = map.grab().toImage();
    const QColor orphan = MapView::damageColourFor(map.palette(), ADE_DAMAGE_ORPHANED);
    // Hatched: the cell holds the damage colour, and is not the file's.
    bool found = false;
    for (int y = 0; y < 6; ++y) {
        for (int x = 0; x < 6; ++x) found = found || after.pixelColor(x, y) == orphan;
    }
    QVERIFY(found);
    QVERIFY(after.pixelColor(1, 1) != file || after.pixelColor(2, 1) != file);
}

void TestMainWindow::selectingAFilePicksOutItsBlocksOnTheMap() {
    // The thing a listing cannot show: where a file actually lives. The map
    // belongs to the disk, so selecting a file must not clear it — it picks
    // that file's blocks out instead.
    QScopedPointer<MainWindow> window(diskWindow(m_image));
    auto *map = window->findChild<MapView *>(QStringLiteral("map"));
    QVERIFY(map);
    map->resize(400, 400);

    const QImage before = map->grab().toImage();

    auto *tree = browser(*window);
    tree->expandItem(tree->topLevelItem(0));
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("data.bin"));
    QVERIFY(file);
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();

    const QImage after = map->grab().toImage();
    QVERIFY2(before != after, "the file's blocks are picked out");

    // Not by clearing the map: most of it is unchanged, because most of the
    // disk is not that file.
    int changed = 0;
    for (int y = 0; y < qMin(before.height(), after.height()); y += 3) {
        for (int x = 0; x < qMin(before.width(), after.width()); x += 3) {
            if (before.pixel(x, y) != after.pixel(x, y)) ++changed;
        }
    }
    const int sampled = (before.height() / 3) * (before.width() / 3);
    QVERIFY2(changed > 0 && changed < sampled / 2,
             qPrintable(QStringLiteral("%1 of %2 sampled pixels changed").arg(changed).arg(sampled)));
}

void TestMainWindow::thereIsADiskMenuOfferedOnlyWithADiskOpen() {
    // What a disk *is* and what it *needs* are the window's two standing
    // questions about the thing on screen, so they get a menu rather than
    // living under File. The dialog itself is modal and cannot be driven
    // headlessly; what it says is tested in the engine and across the ABI.
    MainWindow window;
    QMenu *menu = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (top->text().contains(QStringLiteral("Disk"))) menu = top->menu();
    }
    QVERIFY2(menu, "the menu bar has a Disk menu");
    QVERIFY(!menu->actions().isEmpty());
    QAction *info = menu->actions().first();
    QVERIFY2(info->text().contains(QStringLiteral("information")), qPrintable(info->text()));
    QVERIFY2(!info->isEnabled(), "with no disk open there is nothing to describe");

    window.openImage(m_image);
    auto *tree = browser(window);
    tree->setCurrentItem(tree->topLevelItem(0), 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY(info->isEnabled());

    // And the engine has something to say about that disk, with evidence.
    QVERIFY(ade_specs_unknowable_count() >= 4);
}

void TestMainWindow::theSurfaceViewIsOfferedOnlyWhenTheContainerKnows() {
    // Most containers cannot know. A plain ADF is already sectors and nothing
    // recorded how they were read, so a view of 160 whole tracks would be a
    // measurement nobody made — the item is greyed instead.
    MainWindow window;
    QAction *surface = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("surface"))) surface = item;
        }
    }
    QVERIFY2(surface, "Disk holds a Disk surface... item");
    QVERIFY(!surface->isEnabled());

    window.openImage(m_image);
    auto *tree = browser(window);
    tree->setCurrentItem(tree->topLevelItem(0), 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY2(!surface->isEnabled(),
             "the fixture is a plain ADF, which never recorded its tracks");

    // Disk information is offered for the same disk, so the greying is about
    // this view's data and not about having a disk at all.
    QAction *info = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("information"))) info = item;
        }
    }
    QVERIFY(info && info->isEnabled());
}

void TestMainWindow::theSurfaceTellsItsFourStatesApart() {
    // Four states, and the fourth is the one people forget: a track the
    // container never mentioned is not the same as one that was read and gave
    // nothing. One is missing information, the other is information.
    QPalette palette;
    palette.setColor(QPalette::Base, QColor(36, 36, 36));

    AdeTrack whole{};
    whole.sectors = 11;
    whole.expected = 11;
    whole.source = ADE_TRACK_RAW_MFM;
    AdeTrack partial = whole;
    partial.sectors = 5;
    AdeTrack nothing = whole;
    nothing.sectors = 0;
    AdeTrack absent = whole;
    absent.source = ADE_TRACK_ABSENT;

    QList<QColor> seen;
    for (const AdeTrack &track : {whole, partial, nothing, absent}) {
        const QColor colour = SurfaceView::colourFor(palette, track);
        QVERIFY(colour.isValid());
        for (const QColor &other : seen) QVERIFY2(colour != other, "four distinct states");
        seen << colour;
    }

    // And all four are named in the legend, including the absent one — the
    // block map's legend first showed its faintest swatch as nothing at all.
    const QString legend = SurfaceView::legend(palette);
    for (const QString &word :
         {QStringLiteral("whole"), QStringLiteral("some sectors"),
          QStringLiteral("nothing decoded"), QStringLiteral("not in the container")}) {
        QVERIFY2(legend.contains(word), qPrintable(word));
    }
}

void TestMainWindow::lostFilesComeBackGradedByWhatConfirmsThem() {
    // The grading is the feature. A window that showed these three the same
    // way would be handing over unconfirmed bytes under a real filename,
    // which is the outcome the whole design is arranged to prevent.
    MainWindow window;
    QAction *carve = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("Recover"))) carve = item;
        }
    }
    QVERIFY2(carve, "Disk holds a Recover lost files... item");
    QVERIFY2(!carve->isEnabled(), "nothing is selected yet");

    window.openImage(m_lost);
    auto *tree = browser(window);
    tree->setCurrentItem(tree->topLevelItem(0), 0, QItemSelectionModel::ClearAndSelect);
    QApplication::processEvents();
    QVERIFY2(carve->isEnabled(),
             "offered for any disk: 'nothing was lost' is a result, not an inability");

    // The engine's answer, which the dialog renders. Two files whose data
    // blocks name their headers back, and a directory that has no data blocks
    // and therefore cannot be confirmed by anything.
    const ade::Image image = ade::Image::open(m_lost);
    const ade::Image::Carve found = image.carve();
    QVERIFY(found.count() >= 3);

    int selfEvident = 0;
    int headerOnly = 0;
    for (size_t i = 0; i < found.count(); ++i) {
        if (found.evidence(i) == ADE_EVIDENCE_SELF_EVIDENT) {
            ++selfEvident;
            QCOMPARE(found.confirmed(i), found.size(i));
        }
        if (found.evidence(i) == ADE_EVIDENCE_HEADER) {
            ++headerOnly;
            QCOMPARE(found.confirmed(i), 0u);
        }
        // The block goes in the filename: two lost files routinely share a
        // name, and the block is the only thing that separates them.
        QVERIFY(found.filename(i).startsWith(QString::number(found.block(i)).rightJustified(5, u'0')));
    }
    QVERIFY2(selfEvident >= 2, "the OFS files confirm themselves");
    QVERIFY2(headerOnly >= 1, "the directory cannot be confirmed by anything");
}

void TestMainWindow::whatCannotBeConfirmedIsNeverWritten() {
    // A file on disk with the right name and unconfirmed bytes is worse than
    // no file, because somebody will believe it.
    const ade::Image image = ade::Image::open(m_lost);
    const ade::Image::Carve found = image.carve();
    QVERIFY(found.count() > 0);

    QTemporaryDir out;
    QVERIFY(out.isValid());
    int written = 0;
    for (size_t i = 0; i < found.count(); ++i) {
        const AdeResult result = found.write(image, i, out.path());
        if (found.evidence(i) == ADE_EVIDENCE_HEADER) {
            QCOMPARE(result, ADE_NOT_FOUND);
            QVERIFY2(!QFile::exists(QDir(out.path()).filePath(found.filename(i))),
                     "nothing confirmed it, so nothing was written");
        } else {
            QCOMPARE(result, ADE_OK);
            QFile file(QDir(out.path()).filePath(found.filename(i)));
            QVERIFY(file.exists());
            QCOMPARE(static_cast<quint32>(file.size()), found.confirmed(i));
            ++written;
            // And never over something already there.
            QCOMPARE(found.write(image, i, out.path()), ADE_ALREADY_EXISTS);
        }
    }
    QVERIFY(written > 0);
}

// --- Writing into a disk (D-018) -------------------------------------------

namespace {

// A blank disk of ADE's own making in `dir`, so every edit test starts from a
// disk ADE will edit — and none of them touches the shared fixture.
QString blankDisk(const QTemporaryDir &dir, const QString &name) {
    const QString path = dir.filePath(name);
    QFile::remove(path);
    const QByteArray utf8 = path.toUtf8();
    if (ade_create(utf8.constData(), "ffs-intl", "Work", ADE_DISK_DD, 0) != ADE_OK) return {};
    return path;
}

QByteArray readAll(const QString &path) {
    QFile f(path);
    return f.open(QIODevice::ReadOnly) ? f.readAll() : QByteArray{};
}

void writeFile(const QString &path, const QByteArray &data) {
    QFile f(path);
    QVERIFY(f.open(QIODevice::WriteOnly));
    f.write(data);
}

// What a saved disk holds at `path` in its volume, read back through the
// engine rather than through the window that wrote it.
QByteArray fileOn(const QString &image, const QStringList &path) {
    ade::Image disk = ade::Image::open(image);
    if (!disk) return {};
    quint32 block = disk.rootBlock();
    for (int i = 0; i < path.size(); ++i) {
        const ade::Listing listing = disk.list(ADE_WHOLE_IMAGE, block);
        bool found = false;
        for (size_t e = 0; e < listing.count(); ++e) {
            AdeEntry entry{};
            if (listing.entry(e, &entry) && ade::latin1(entry.name) == path[i]) {
                block = entry.block;
                found = true;
            }
        }
        if (!found) return {};
    }
    return disk.read(ADE_WHOLE_IMAGE, block).data();
}

// Drive a drop through the event system, as a file manager would.
void dropOnto(ImageTree *tree, const QPoint &at, const QStringList &paths) {
    auto *mime = new QMimeData;
    QList<QUrl> urls;
    for (const QString &p : paths) urls << QUrl::fromLocalFile(p);
    mime->setUrls(urls);
    QDragEnterEvent enter(at, Qt::CopyAction, mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(tree->viewport(), &enter);
    QDragMoveEvent move(at, Qt::CopyAction, mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(tree->viewport(), &move);
    QDropEvent drop(QPointF(at), Qt::CopyAction, mime, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(tree->viewport(), &drop);
    delete mime;
}

}  // namespace

void TestMainWindow::filesDroppedOntoADiskAreCopiedOnInMemory() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    QVERIFY(!disk.isEmpty());
    const QByteArray pristine = readAll(disk);

    // A file, and a folder holding a file and a folder of its own.
    const QString notes = dir.filePath(QStringLiteral("notes.txt"));
    writeFile(notes, "hello from the host\n");
    QDir(dir.path()).mkpath(QStringLiteral("Drawer/Inner"));
    writeFile(dir.filePath(QStringLiteral("Drawer/a.txt")), "a");
    writeFile(dir.filePath(QStringLiteral("Drawer/Inner/b.txt")), "bb");

    MainWindow window;
    window.openImage(disk);
    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QCOMPARE(root->childCount(), 0);

    QCOMPARE(window.addFiles(root, {notes, dir.filePath(QStringLiteral("Drawer"))}), 5);
    root = browser(window)->topLevelItem(0);
    QVERIFY(childNamed(root, QStringLiteral("notes.txt")));
    QTreeWidgetItem *drawer = childNamed(root, QStringLiteral("Drawer"));
    QVERIFY(drawer);
    drawer->setExpanded(true);
    QVERIFY(childNamed(drawer, QStringLiteral("a.txt")));
    QVERIFY(childNamed(drawer, QStringLiteral("Inner")));

    // Said on the row, and nothing has reached the file.
    QVERIFY2(root->text(0).contains(QStringLiteral("unsaved")), qPrintable(root->text(0)));
    QVERIFY(window.windowTitle().startsWith(QLatin1Char('*')));
    QCOMPARE(readAll(disk), pristine);
}

void TestMainWindow::aRealDropOntoAFolderRowLandsInThatFolder() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("dropped.bin"));
    writeFile(host, QByteArray(3000, 'x'));

    MainWindow window;
    window.resize(900, 600);
    window.show();
    QVERIFY(QTest::qWaitForWindowExposed(&window));
    window.openImage(disk);
    auto *tree = browser(window);
    QVERIFY(window.makeFolder(tree->topLevelItem(0), QStringLiteral("Target")));

    QTreeWidgetItem *target = childNamed(tree->topLevelItem(0), QStringLiteral("Target"));
    QVERIFY(target);
    const QPoint at = tree->visualItemRect(target).center();
    dropOnto(tree, at, {host});

    target = childNamed(tree->topLevelItem(0), QStringLiteral("Target"));
    QVERIFY(target);
    target->setExpanded(true);
    QVERIFY2(childNamed(target, QStringLiteral("dropped.bin")),
             "a file dropped on a folder row goes into that folder");
    QVERIFY(!childNamed(tree->topLevelItem(0), QStringLiteral("dropped.bin")));
}

void TestMainWindow::aDropOnEmptySpaceStillOpensTheImage() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    MainWindow window;
    window.resize(900, 600);
    window.show();
    QVERIFY(QTest::qWaitForWindowExposed(&window));
    auto *tree = browser(window);
    // Well below the only row there will be.
    dropOnto(tree, QPoint(20, tree->viewport()->height() - 5), {disk});
    QCOMPARE(window.imageCount(), size_t(1));
    dropOnto(tree, QPoint(20, tree->viewport()->height() - 5), {m_image});
    QCOMPARE(window.imageCount(), size_t(2));
    QVERIFY2(!tree->topLevelItem(0)->text(0).contains(QStringLiteral("unsaved")),
             "opening a second disk edits nothing");
}

void TestMainWindow::aDropThatStartedInTheTreeIsNotCopiedBackIn() {
    // Dragging a file out and letting go a pixel from where it started would
    // otherwise copy the file onto its own disk — or fail with "already
    // exists", which would read as a fault for doing nothing.
    MainWindow window;
    auto *tree = browser(window);
    QMimeData mime;
    mime.setUrls({QUrl::fromLocalFile(QStringLiteral("/tmp/anything"))});
    QVERIFY2(tree->wouldAccept(nullptr, &mime), "a drag from outside the window is taken");
    QVERIFY2(!tree->wouldAccept(tree, &mime), "a drag out of the tree is not taken back");
    QMimeData text;
    text.setText(QStringLiteral("not files"));
    QVERIFY(!tree->wouldAccept(nullptr, &text));
    // And the search results take no drops at all.
    QVERIFY(!results(window)->wouldAccept(nullptr, &mime));
}

void TestMainWindow::savingNeverLandsOnTheOriginal() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QByteArray pristine = readAll(disk);
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    window.openImage(disk);
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("Saved")));

    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QVERIFY(!window.saveImageAs(root, disk));
    QCOMPARE(errors.size(), 1);
    QVERIFY2(errors.first().contains(QStringLiteral("opened from")), qPrintable(errors.first()));
    QCOMPARE(readAll(disk), pristine);

    const QString copy = dir.filePath(QStringLiteral("copy.adf"));
    QVERIFY(window.saveImageAs(root, copy));
    root = browser(window)->topLevelItem(0);
    QVERIFY2(!root->text(0).contains(QStringLiteral("unsaved")), qPrintable(root->text(0)));
    QVERIFY(!window.windowTitle().startsWith(QLatin1Char('*')));

    // The saved disk holds the folder; the original does not.
    ade::Image saved = ade::Image::open(copy);
    QVERIFY(saved);
    QCOMPARE(saved.list(ADE_WHOLE_IMAGE, saved.rootBlock()).count(), size_t(1));
    QCOMPARE(saved.findingCount(), size_t(0));
    QCOMPARE(readAll(disk), pristine);
}

void TestMainWindow::undoAndRedoRebuildTheTree() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    MainWindow window;
    window.openImage(disk);
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("One")));
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("Two")));
    QCOMPARE(browser(window)->topLevelItem(0)->childCount(), 2);

    // Select a row that the undo is about to remove: the window must let go
    // of it rather than keep a pointer into a deleted row.
    QTreeWidgetItem *two = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Two"));
    browser(window)->selectionModel()->select(browser(window)->indexFromItem(two),
                                              QItemSelectionModel::ClearAndSelect);
    QVERIFY(window.undoEdit());
    QCOMPARE(browser(window)->topLevelItem(0)->childCount(), 1);
    QVERIFY(!childNamed(browser(window)->topLevelItem(0), QStringLiteral("Two")));
    QVERIFY(window.redoEdit());
    QVERIFY(childNamed(browser(window)->topLevelItem(0), QStringLiteral("Two")));
    QVERIFY(window.undoEdit());
    QVERIFY(window.undoEdit());
    QCOMPARE(browser(window)->topLevelItem(0)->childCount(), 0);
    QVERIFY(!window.undoEdit());
}

void TestMainWindow::closingWithUnsavedEditsAsksFirst() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    MainWindow window;
    QStringList asked;
    bool answer = false;
    window.setDiscardConfirmation([&](const QString &question) {
        asked << question;
        return answer;
    });
    window.openImage(disk);
    QVERIFY(window.closeAll());
    QVERIFY2(asked.isEmpty(), "nothing edited, nothing to ask");

    window.openImage(disk);
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("Edit")));
    QVERIFY(!window.closeAll());
    QCOMPARE(asked.size(), 1);
    QVERIFY(asked.first().contains(QStringLiteral("blank.adf")));
    QCOMPARE(window.imageCount(), size_t(1));

    answer = true;
    QVERIFY(window.closeAll());
    QCOMPARE(window.imageCount(), size_t(0));
}

void TestMainWindow::aRefusedCopySaysWhyAndKeepsTheRest() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString good = dir.filePath(QStringLiteral("fine.txt"));
    const QString clash = dir.filePath(QStringLiteral("FINE.TXT"));
    const QString huge = dir.filePath(QStringLiteral("huge.bin"));
    const QString foreign = dir.filePath(QStringLiteral("日本.txt"));
    writeFile(good, "ok");
    writeFile(huge, QByteArray(2'000'000, 'z'));
    writeFile(foreign, "no");
    QDir(dir.path()).mkpath(QStringLiteral("again"));
    writeFile(clash, "same name to AmigaDOS");

    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    window.openImage(disk);
    const int made = window.addFiles(browser(window)->topLevelItem(0), {good, huge, foreign, clash});
    QCOMPARE(made, 1);
    QCOMPARE(errors.size(), 1);
    const QString &why = errors.first();
    QVERIFY2(why.contains(QStringLiteral("huge.bin")) && why.contains(QStringLiteral("space")),
             qPrintable(why));
    QVERIFY2(why.contains(QStringLiteral("Latin-1")), qPrintable(why));
    QVERIFY2(why.contains(QStringLiteral("already exists")), qPrintable(why));
    QVERIFY(childNamed(browser(window)->topLevelItem(0), QStringLiteral("fine.txt")));

    const QString copy = dir.filePath(QStringLiteral("copy.adf"));
    QVERIFY(window.saveImageAs(nullptr, copy));
    QCOMPARE(fileOn(copy, {QStringLiteral("fine.txt")}), QByteArray("ok"));
}

void TestMainWindow::aPartitionOfAHardDiskIsWrittenIntoAndTheDiskRowIsNot() {
    // F-038: a partition is edited like a floppy; the disk's own row, which
    // is no volume, is refused with a reason rather than an edit landing in
    // a partition nobody chose.
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    window.openImage(m_device);
    auto *tree = browser(window);
    QVERIFY(!window.makeFolder(tree->topLevelItem(0), QStringLiteral("Nowhere")));
    QCOMPARE(errors.size(), 1);
    QVERIFY2(errors.first().contains(QStringLiteral("partition")), qPrintable(errors.first()));
    QCOMPARE(window.repairDisk(tree->topLevelItem(0)), QString());
    QCOMPARE(errors.size(), 2);
    QVERIFY2(errors.last().contains(QStringLiteral("choose the partition")),
             qPrintable(errors.last()));

    // In DH1: a folder, renamed. DH0 is untouched.
    QVERIFY(window.makeFolder(tree->topLevelItem(0)->child(1), QStringLiteral("Docs")));
    QTreeWidgetItem *docs = childNamed(tree->topLevelItem(0)->child(1), QStringLiteral("Docs"));
    QVERIFY(docs);
    QVERIFY(window.renameItem(docs, QStringLiteral("Papers")));
    QVERIFY(childNamed(tree->topLevelItem(0)->child(1), QStringLiteral("Papers")));
    QVERIFY(!childNamed(tree->topLevelItem(0)->child(0), QStringLiteral("Papers")));
    QVERIFY(childNamed(tree->topLevelItem(0)->child(0), QStringLiteral("startup-sequence")));

    // A partition's own row is not an entry to delete.
    QVERIFY(!window.deleteItem(tree->topLevelItem(0)->child(1)));
    QCOMPARE(window.repairDisk(tree->topLevelItem(0)->child(1)), QStringLiteral("nothing to repair"));

    // Saved, the folder is in DH1 of the copy.
    const QString copy = m_dir.filePath(QStringLiteral("edited-device.hdf"));
    QVERIFY(window.saveImageAs(tree->topLevelItem(0), copy));
    MainWindow again;
    again.openImage(copy);
    QTreeWidgetItem *reopened = browser(again)->topLevelItem(0);
    QVERIFY(reopened);
    QVERIFY(childNamed(reopened->child(1), QStringLiteral("Papers")));
    QVERIFY(!childNamed(reopened->child(0), QStringLiteral("Papers")));
}

// --- The Assembly view (F-032) ---------------------------------------------

namespace {

// Select a row the way a click does, and bring the Assembly tab forward.
QPlainTextEdit *showAssembly(MainWindow &window, QTreeWidgetItem *item) {
    auto *tree = browser(window);
    tree->selectionModel()->select(tree->indexFromItem(item),
                                   QItemSelectionModel::ClearAndSelect);
    auto *asmView = window.findChild<QPlainTextEdit *>(QStringLiteral("assembly"));
    if (!asmView) return nullptr;
    auto *tabs = window.findChild<QTabWidget *>();
    for (QTabWidget *t : window.findChildren<QTabWidget *>()) {
        for (int i = 0; i < t->count(); ++i) {
            if (t->tabText(i) == QStringLiteral("Assembly")) tabs = t;
        }
    }
    for (int i = 0; i < tabs->count(); ++i) {
        if (tabs->tabText(i) == QStringLiteral("Assembly")) tabs->setCurrentIndex(i);
    }
    return asmView;
}

QString assemblyStatus(MainWindow &window) {
    auto *label = window.findChild<QLabel *>(QStringLiteral("assemblyStatus"));
    return label ? label->text() : QString{};
}

// A minimal AmigaDOS executable: one code hunk, `moveq #0,d0 / rts`.
QByteArray program() {
    const quint32 longs[] = {0x3F3, 0, 1, 0, 0, 1, 0x3E9, 1, 0x70004E75, 0x3F2};
    QByteArray out;
    for (quint32 v : longs) {
        out.append(static_cast<char>(v >> 24));
        out.append(static_cast<char>(v >> 16));
        out.append(static_cast<char>(v >> 8));
        out.append(static_cast<char>(v));
    }
    return out;
}

}  // namespace

void TestMainWindow::aProgramShowsItsCodeInTheAssemblyView() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("Hello"));
    writeFile(host, program());
    MainWindow window;
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Hello"));
    QVERIFY(row);

    QPlainTextEdit *view = showAssembly(window, row);
    QVERIFY(view);
    const QString text = view->toPlainText();
    QVERIFY2(text.contains(QStringLiteral("moveq   #0,d0")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("hunk 0: CODE")), qPrintable(text));
    QVERIFY2(assemblyStatus(window).contains(QStringLiteral("2 instructions")),
             qPrintable(assemblyStatus(window)));
    auto *raw = window.findChild<QPushButton *>(QStringLiteral("assemblyRaw"));
    QVERIFY(raw && raw->isHidden());

    // Each instruction says what it does, at the end of its line — and the
    // column can be turned off without decoding again.
    QVERIFY2(text.contains(QStringLiteral("; d0 = 0")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("; return from the subroutine")), qPrintable(text));
    auto *explain = window.findChild<QCheckBox *>(QStringLiteral("assemblyExplain"));
    QVERIFY(explain && explain->isChecked());
    explain->setChecked(false);
    const QString plain = view->toPlainText();
    QVERIFY2(!plain.contains(QStringLiteral("; d0 = 0")), qPrintable(plain));
    QVERIFY(plain.contains(QStringLiteral("moveq   #0,d0")));
    explain->setChecked(true);
    QVERIFY(view->toPlainText().contains(QStringLiteral("; d0 = 0")));
}

// The views beside the listing (D-021).
void TestMainWindow::theViewsBesideTheListingFollowTheCode() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("Hello"));
    writeFile(host, program());
    MainWindow window;
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Hello"));
    QVERIFY(row);
    QPlainTextEdit *view = showAssembly(window, row);
    QVERIFY(view);
    auto *show = window.findChild<QComboBox *>(QStringLiteral("assemblyShow"));
    auto *explain = window.findChild<QCheckBox *>(QStringLiteral("assemblyExplain"));
    auto *save = window.findChild<QPushButton *>(QStringLiteral("assemblySave"));
    QVERIFY(show && explain && save);
    QVERIFY(save->isEnabled());
    const auto pick = [show](const QString &name) {
        show->setCurrentIndex(show->findText(name));
    };

    pick(QStringLiteral("Functions"));
    QVERIFY2(view->toPlainText().contains(QStringLiteral("h0_0000 (entry)")),
             qPrintable(view->toPlainText()));
    // The explanations belong to the listing.
    QVERIFY(!explain->isEnabled());
    QVERIFY2(assemblyStatus(window).contains(QStringLiteral("functions")),
             qPrintable(assemblyStatus(window)));

    pick(QStringLiteral("Source"));
    const QString source = view->toPlainText();
    QVERIFY2(source.contains(QStringLiteral("SECTION\thunk0,CODE")) &&
                 source.contains(QStringLiteral("moveq   #0,d0")),
             qPrintable(source));

    pick(QStringLiteral("Call graph"));
    QVERIFY(view->toPlainText().contains(QStringLiteral("h0_0000 (entry)")));

    // The disk's boot code has no source: it is not a program file.
    showAssembly(window, browser(window)->topLevelItem(0));
    pick(QStringLiteral("Source"));
    QVERIFY(view->toPlainText().isEmpty());
    QVERIFY(!save->isEnabled());

    pick(QStringLiteral("Listing"));
    showAssembly(window, row);
    QVERIFY(explain->isEnabled());
    QVERIFY(view->toPlainText().contains(QStringLiteral("moveq   #0,d0")));
}

// The segment bar beside the listing (F-036).
void TestMainWindow::theSegmentBarDrawsTheProgramAndGoesWhereItIsClicked() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("Hello"));
    writeFile(host, program());
    MainWindow window;
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Hello"));
    QVERIFY(row);
    QPlainTextEdit *view = showAssembly(window, row);
    QVERIFY(view);
    auto *bar = window.findChild<SegmentBar *>(QStringLiteral("assemblySegments"));
    QVERIFY(bar);
    QVERIFY(!bar->isHidden());
    // moveq and rts, both reached: one run of four bytes.
    QCOMPARE(bar->runs().size(), 1);
    QCOMPARE(bar->runs().first().kind, ADE_SEG_REACHED);
    QCOMPARE(bar->runs().first().length, 4u);

    // A click's offset lands the listing on the line holding it.
    view->moveCursor(QTextCursor::Start);
    emit bar->jumpTo(bar->runs().first().offset + 2);
    QVERIFY2(view->textCursor().block().text().contains(QStringLiteral("rts")),
             qPrintable(view->textCursor().block().text()));

    // The bar goes with the listing: another view has none.
    auto *show = window.findChild<QComboBox *>(QStringLiteral("assemblyShow"));
    show->setCurrentIndex(show->findText(QStringLiteral("Strings")));
    QVERIFY(bar->isHidden());
    QVERIFY2(view->toPlainText().contains(QStringLiteral("0 strings")),
             qPrintable(view->toPlainText()));
    show->setCurrentIndex(show->findText(QStringLiteral("Variables")));
    QVERIFY(view->toPlainText().contains(QStringLiteral("0 variables")));
    show->setCurrentIndex(show->findText(QStringLiteral("Listing")));
    QVERIFY(!bar->isHidden());
}

namespace {

// `bsr.s $4; rts` then, at 4, `moveq #1,d0; rts`.
QByteArray callingProgram() {
    const quint32 longs[] = {0x3F3, 0, 1, 0, 0, 2, 0x3E9, 2, 0x61024E75, 0x70014E75, 0x3F2};
    QByteArray out;
    for (quint32 v : longs) {
        for (int shift : {24, 16, 8, 0}) out.append(static_cast<char>(v >> shift));
    }
    return out;
}

// The block holding `text`, or -1.
int blockWith(QPlainTextEdit *view, const QString &text) {
    for (QTextBlock b = view->document()->begin(); b.isValid(); b = b.next()) {
        if (b.text().contains(text)) return b.blockNumber();
    }
    return -1;
}

void press(QWidget *target, int key, Qt::KeyboardModifiers modifiers = Qt::NoModifier) {
    QKeyEvent down(QEvent::KeyPress, key, modifiers);
    QApplication::sendEvent(target, &down);
}

}  // namespace

// The Atari engine's control-flow and call-graph windows.
void TestMainWindow::aFunctionAndTheProgramDrawAsGraphs() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("Caller"));
    writeFile(host, callingProgram());
    MainWindow window;
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Caller"));
    QPlainTextEdit *view = showAssembly(window, row);
    QVERIFY(view);
    const int call = blockWith(view, QStringLiteral("bsr.s   h0_0004"));
    QVERIFY(call >= 0);

    // The entry function: bsr and rts, one block.
    QVERIFY(window.drawAssemblyGraph(call, false));
    auto *graph = window.findChild<GraphView *>(QStringLiteral("assemblyGraphView"));
    QVERIFY(graph);
    QCOMPARE(graph->nodeCount(), 1);

    // The call graph: two functions, one call.
    QVERIFY(window.drawAssemblyGraph(call, true));
    QCOMPARE(graph->nodeCount(), 2);
    QCOMPARE(graph->edgeCount(), 1);
    // A node double-clicked goes to it in the listing.
    emit graph->activated(32 + 4);  // the code starts 32 bytes into the file
    QVERIFY2(view->textCursor().block().text().contains(QStringLiteral("moveq   #1,d0")),
             qPrintable(view->textCursor().block().text()));
}

// Moving about the listing, as the Atari engine's listing allowed.
void TestMainWindow::theListingIsSomethingToMoveAboutIn() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("Caller"));
    writeFile(host, callingProgram());
    MainWindow window;
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Caller"));
    QVERIFY(row);
    QPlainTextEdit *view = showAssembly(window, row);
    QVERIFY(view);
    const int call = blockWith(view, QStringLiteral("bsr.s   h0_0004"));
    const int target = blockWith(view, QStringLiteral("moveq   #1,d0"));
    QVERIFY2(call >= 0 && target > call, qPrintable(view->toPlainText()));

    // The call is coloured as a call, from the instruction column on, and
    // the line after it is not.
    const auto weightAt = [view](int block) {
        for (const QTextLayout::FormatRange &r :
             view->document()->findBlockByNumber(block).layout()->formats()) {
            if (r.start == 36) return r.format.fontWeight();
        }
        return static_cast<int>(QFont::Normal);
    };
    QCOMPARE(weightAt(call), static_cast<int>(QFont::DemiBold));
    QCOMPARE(weightAt(target), static_cast<int>(QFont::Normal));

    // Enter on the call goes where it calls; Alt+Left comes back.
    view->setTextCursor(QTextCursor(view->document()->findBlockByNumber(call)));
    press(view, Qt::Key_Return);
    QCOMPARE(view->textCursor().blockNumber(), target);
    // There, the strip says what refers to it, and is a link back.
    auto *refs = window.findChild<QLabel *>(QStringLiteral("assemblyReferrers"));
    QVERIFY(refs && !refs->isHidden());
    QVERIFY2(refs->text().contains(QStringLiteral("bsr.s")), qPrintable(refs->text()));
    press(view, Qt::Key_Left, Qt::AltModifier);
    QCOMPARE(view->textCursor().blockNumber(), call);
    auto *forward = window.findChild<QToolButton *>(QStringLiteral("assemblyForward"));
    QVERIFY(forward && forward->isEnabled());
    forward->click();
    QCOMPARE(view->textCursor().blockNumber(), target);

    // A name double-clicked in another view goes to it in the listing.
    auto *show = window.findChild<QComboBox *>(QStringLiteral("assemblyShow"));
    show->setCurrentIndex(show->findText(QStringLiteral("Functions")));
    const int named = blockWith(view, QStringLiteral("h0_0004"));
    QVERIFY(named >= 0);
    QTextCursor on(view->document()->findBlockByNumber(named));
    on.setPosition(on.position() + 2);
    const QPoint at = view->cursorRect(on).center();
    QMouseEvent click(QEvent::MouseButtonDblClick, at, view->viewport()->mapToGlobal(at),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    QApplication::sendEvent(view->viewport(), &click);
    QCOMPARE(show->currentText(), QStringLiteral("Listing"));
    QVERIFY2(view->textCursor().block().text().contains(QStringLiteral("moveq   #1,d0")),
             qPrintable(view->textCursor().block().text()));
}

// Names and comments (D-022), kept in a projects folder of the test's own.
void TestMainWindow::aPlaceTakesANameAndALineAComment() {
    QTemporaryDir dir;
    const QByteArray before = qgetenv("ADE_PROJECTS");
    qputenv("ADE_PROJECTS", dir.filePath(QStringLiteral("projects")).toUtf8());
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("Hello"));
    writeFile(host, program());
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Hello"));
    QVERIFY(row);
    QPlainTextEdit *view = showAssembly(window, row);
    QVERIFY(view);
    const QStringList lines = view->toPlainText().split(QLatin1Char('\n'));
    int moveq = -1;
    for (int i = 0; i < lines.size(); ++i) {
        if (lines[i].contains(QStringLiteral("moveq   #0,d0"))) moveq = i;
    }
    QVERIFY(moveq >= 0);

    QVERIFY(window.annotateAssemblyLine(moveq, QStringLiteral("Start"), false));
    QVERIFY2(view->toPlainText().contains(QStringLiteral("\nStart:\n")),
             qPrintable(view->toPlainText()));
    QVERIFY(view->toPlainText().contains(QStringLiteral("names and comments are yours")));
    // The line moved down by the label and the note; find it again.
    const QStringList named = view->toPlainText().split(QLatin1Char('\n'));
    moveq = static_cast<int>(named.indexOf(QRegularExpression(QStringLiteral(".*moveq.*"))));
    QVERIFY(window.annotateAssemblyLine(moveq, QStringLiteral("returns nothing"), true));
    QVERIFY(view->toPlainText().contains(QStringLiteral("; returns nothing\n")));

    // A register is refused, with the reason, and nothing changes.
    const QStringList now = view->toPlainText().split(QLatin1Char('\n'));
    moveq = static_cast<int>(now.indexOf(QRegularExpression(QStringLiteral(".*moveq.*"))));
    QVERIFY(!window.annotateAssemblyLine(moveq, QStringLiteral("d0"), false));
    QCOMPARE(errors.size(), 1);
    QVERIFY2(errors.first().contains(QStringLiteral("register")), qPrintable(errors.first()));
    QVERIFY(view->toPlainText().contains(QStringLiteral("\nStart:\n")));

    // The other views use the name.
    auto *show = window.findChild<QComboBox *>(QStringLiteral("assemblyShow"));
    show->setCurrentIndex(show->findText(QStringLiteral("Functions")));
    QVERIFY(view->toPlainText().contains(QStringLiteral("Start (entry)")));
    show->setCurrentIndex(show->findText(QStringLiteral("Listing")));

    // Empty clears; with nothing left, the notes file goes.
    QVERIFY(window.annotateAssemblyLine(moveq, QString(), false));
    const QStringList cleared = view->toPlainText().split(QLatin1Char('\n'));
    moveq = static_cast<int>(cleared.indexOf(QRegularExpression(QStringLiteral(".*moveq.*"))));
    QVERIFY(window.annotateAssemblyLine(moveq, QString(), true));
    QVERIFY(!view->toPlainText().contains(QStringLiteral("Start")));
    QVERIFY(QDir(dir.filePath(QStringLiteral("projects"))).entryList(QDir::Files).isEmpty());
    if (before.isEmpty()) {
        qunsetenv("ADE_PROJECTS");
    } else {
        qputenv("ADE_PROJECTS", before);
    }
}

void TestMainWindow::aFileThatIsNotAProgramSaysWhyAndCanBeDecodedAnyway() {
    MainWindow window;
    window.openImage(m_image);
    QTreeWidgetItem *startup = childNamed(browser(window)->topLevelItem(0),
                                          QStringLiteral("startup"));
    QVERIFY(startup);
    QPlainTextEdit *view = showAssembly(window, startup);
    QVERIFY(view);
    QVERIFY(view->toPlainText().isEmpty());
    QVERIFY2(assemblyStatus(window).contains(QStringLiteral("not an AmigaDOS executable")),
             qPrintable(assemblyStatus(window)));

    auto *raw = window.findChild<QPushButton *>(QStringLiteral("assemblyRaw"));
    QVERIFY(raw && !raw->isHidden());
    raw->click();
    QVERIFY(!view->toPlainText().isEmpty());
    // A guess says it is one, in the listing and beside it.
    QVERIFY(view->toPlainText().startsWith(QStringLiteral("; not an executable")));
    QVERIFY(assemblyStatus(window).contains(QStringLiteral("guess")));

    // Moving on and back forgets the request: a guess is never the default.
    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    showAssembly(window, root);
    showAssembly(window, startup);
    QVERIFY(view->toPlainText().isEmpty());
}

void TestMainWindow::theDiskRowShowsItsBootCodeAndAFolderSaysItHasNone() {
    MainWindow window;
    window.openImage(m_image);
    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QPlainTextEdit *view = showAssembly(window, root);
    QVERIFY(view);
    // The fixture's bootblock has its header and no code, which is said.
    QVERIFY2(view->toPlainText().contains(QStringLiteral("no boot code")),
             qPrintable(view->toPlainText()));
    QTreeWidgetItem *tools = childNamed(root, QStringLiteral("Tools"));
    QVERIFY(tools);
    showAssembly(window, tools);
    QVERIFY(assemblyStatus(window).contains(QStringLiteral("folder")));
    auto *raw = window.findChild<QPushButton *>(QStringLiteral("assemblyRaw"));
    QVERIFY(raw && raw->isHidden());
}

// The Decoded view (F-033): a file ADE recognises, in words.
namespace {

QTextBrowser *showDecoded(MainWindow &window, QTreeWidgetItem *item) {
    auto *tree = browser(window);
    tree->selectionModel()->select(tree->indexFromItem(item), QItemSelectionModel::ClearAndSelect);
    bringForward(window, QStringLiteral("Decoded"));
    return window.findChild<QTextBrowser *>(QStringLiteral("decoded"));
}

// Preferences as a Kickstart 1.3 Workbench would save them, near enough:
// Topaz 8, a white background, and the pointer's top-left pixel in colour 17,
// which is red.
QByteArray preferences() {
    QByteArray out(232, '\0');
    out[0] = 8;
    out[32] = static_cast<char>(0x80);
    out[102] = 0x0F;
    out[110] = 0x0F;
    out[111] = static_cast<char>(0xFF);
    return out;
}

}  // namespace

void TestMainWindow::preferencesReadInWordsInTheDecodedView() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    const QString host = dir.filePath(QStringLiteral("system-configuration"));
    writeFile(host, preferences());
    MainWindow window;
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row =
        childNamed(browser(window)->topLevelItem(0), QStringLiteral("system-configuration"));
    QVERIFY(row);

    QTextBrowser *view = showDecoded(window, row);
    QVERIFY(view);
    const QString text = view->toPlainText();
    QVERIFY2(text.contains(QStringLiteral("Preferences")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("80 columns (Topaz 8)")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("Workbench colours")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("$fff")), qPrintable(text));

    // The colour is shown as a colour, not only named: a framed swatch, so
    // white shows on a white page.
    const QImage white = view->document()
                             ->resource(QTextDocument::ImageResource,
                                        QUrl(QStringLiteral("ade-decoded:swatch/ffffff")))
                             .value<QImage>();
    QVERIFY2(!white.isNull(), "a swatch for colour 0");
    QCOMPARE(QColor(white.pixel(white.width() / 2, white.height() / 2)), QColor(Qt::white));
    QCOMPARE(QColor(white.pixel(0, 0)), view->palette().color(QPalette::Text));

    // And the pointer as a picture: scaled up, its first pixel red.
    const QVariant picture = view->document()->resource(QTextDocument::ImageResource,
                                                         QUrl(QStringLiteral("ade-decoded:picture")));
    const QImage image = picture.value<QImage>();
    QCOMPARE(image.size(), QSize(128, 128));
    QCOMPARE(QColor(image.pixel(0, 0)), QColor(0xFF, 0, 0));

    // Closing the disk leaves nothing of it behind. Its edit (the file added
    // above) is discarded without asking.
    window.setDiscardConfirmation([](const QString &) { return true; });
    QVERIFY(window.closeAll());
    QVERIFY2(!view->toPlainText().contains(QStringLiteral("Topaz")), qPrintable(view->toPlainText()));
}

void TestMainWindow::anIconIsDrawnTwiceAsTallAsWideInItsWorkbenchColours() {
    // A revision-1 tool icon: 16 x 4, two planes, the top-left pixel pen 1,
    // complemented when selected. Built by hand from the layout SPEC gives.
    QByteArray icon(78, '\0');
    auto put = [&icon](int at, quint32 v, int n) {
        for (int i = 0; i < n; ++i) icon[at + i] = char(v >> (8 * (n - 1 - i)));
    };
    put(0, 0xE310, 2);
    put(2, 1, 2);
    put(16, 4, 2);          // GFLG_GADGIMAGE, complement on selection
    put(22, 1, 4);          // GadgetRender
    put(44, 1, 4);          // UserData: revision 1
    icon[48] = 3;           // WBTOOL
    put(58, 0x80000000, 4); // no position
    QByteArray image(20, '\0');
    image[5] = 16;
    image[7] = 4;
    image[9] = 2;
    image[14] = 3;
    icon += image;
    QByteArray planes(2 * 4 * 2, '\0');
    planes[0] = char(0x80);
    icon += planes;

    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("icons.adf"));
    const QString host = dir.filePath(QStringLiteral("Tool.info"));
    writeFile(host, icon);
    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("Tool.info"));
    QVERIFY(row);

    QTextBrowser *view = showDecoded(window, row);
    QVERIFY(view);
    const QString text = view->toPlainText();
    QVERIFY2(text.contains(QStringLiteral("Workbench icon: Tool")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("$aaa, Workbench 2.0's colour 0")), qPrintable(text));

    // The icon and its complement, 36 x 4 with the gap, each pixel 8 wide
    // and 16 tall; pen 1 in Workbench 2.0's black, pen 0 its grey.
    const QImage image2 = view->document()
                              ->resource(QTextDocument::ImageResource,
                                         QUrl(QStringLiteral("ade-decoded:picture")))
                              .value<QImage>();
    QCOMPARE(image2.size(), QSize(36 * 8, 4 * 16));
    QCOMPARE(QColor(image2.pixel(0, 15)), QColor(0, 0, 0));
    QCOMPARE(QColor(image2.pixel(8, 0)), QColor(0xAA, 0xAA, 0xAA));
    QCOMPARE(QColor(image2.pixel(0, 16)), QColor(0xAA, 0xAA, 0xAA));
}

void TestMainWindow::aSoundIsConvertedToWhatTheDeviceTakes() {
    const QByteArray samples = QByteArray::fromHex("007f8001");
    // Its own rate, 16-bit: each sample 256 times as large.
    QAudioFormat mono;
    mono.setSampleRate(8000);
    mono.setChannelCount(1);
    mono.setSampleFormat(QAudioFormat::Int16);
    const QByteArray wide = SoundPlayer::convert(samples, 8000, mono);
    QCOMPARE(wide.size(), 8);
    const auto at16 = [&wide](int i) {
        qint16 v;
        std::memcpy(&v, wide.constData() + 2 * i, 2);
        return v;
    };
    QCOMPARE(at16(0), qint16(0));
    QCOMPARE(at16(1), qint16(127 * 256));
    QCOMPARE(at16(2), qint16(-32768));
    QCOMPARE(at16(3), qint16(256));

    // Twice the rate, two channels, floats: twice the frames, each in both
    // channels, and the one between two samples half way along the line.
    QAudioFormat stereo;
    stereo.setSampleRate(16000);
    stereo.setChannelCount(2);
    stereo.setSampleFormat(QAudioFormat::Float);
    const QByteArray f = SoundPlayer::convert(samples, 8000, stereo);
    QCOMPARE(f.size(), 8 * 2 * 4);
    const auto atF = [&f](int i) {
        float v;
        std::memcpy(&v, f.constData() + 4 * i, 4);
        return v;
    };
    QCOMPARE(atF(0), atF(1));
    QCOMPARE(atF(2), 127.0f / 256.0f);
    QCOMPARE(atF(3), atF(2));
    QCOMPARE(atF(4), 127.0f / 128.0f);

    // Unsigned 8-bit: silence is 128.
    QAudioFormat u8 = mono;
    u8.setSampleFormat(QAudioFormat::UInt8);
    QCOMPARE(SoundPlayer::convert(samples, 8000, u8), QByteArray::fromHex("80ff0081"));
    // Nothing to convert, or no rate: nothing.
    QVERIFY(SoundPlayer::convert({}, 8000, mono).isEmpty());
    QVERIFY(SoundPlayer::convert(samples, 0, mono).isEmpty());
}

void TestMainWindow::aSoundInTheDecodedViewCanBePlayedAndStopped() {
    // An IFF 8SVX sound: a second of silence at 8000 samples a second, so
    // the test is not heard on a machine that has speakers.
    const int count = 8000;
    QByteArray vhdr(20, '\0');
    vhdr[2] = char(count >> 8);
    vhdr[3] = char(count & 0xFF);
    vhdr[12] = char(8000 >> 8);
    vhdr[13] = char(8000 & 0xFF);
    vhdr[14] = 1;
    vhdr[17] = 1;
    const auto chunk = [](const char *id, const QByteArray &data) {
        QByteArray c(id, 4);
        const quint32 n = quint32(data.size());
        for (int i = 3; i >= 0; --i) c += char(n >> (8 * i));
        return c + data;
    };
    const QByteArray inner =
        QByteArray("8SVX") + chunk("VHDR", vhdr) + chunk("BODY", QByteArray(count, '\0'));

    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("sounds.adf"));
    const QString host = dir.filePath(QStringLiteral("beep.sfx"));
    writeFile(host, chunk("FORM", inner));
    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("beep.sfx"));
    QVERIFY(row);

    QTextBrowser *view = showDecoded(window, row);
    QVERIFY(view);
    const QString text = view->toPlainText();
    QVERIFY2(text.contains(QStringLiteral("Play")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("Stop")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("1.00 seconds at 8,000 samples a second")) ||
                 text.contains(QStringLiteral("1.00 seconds at 8000 samples a second")),
             qPrintable(text));
    QVERIFY2(view->toHtml().contains(QStringLiteral("ade-decoded:play/0")), "a link to play it");

    // Played: through the audio output if there is one, and if not, saying
    // so rather than failing quietly.
    auto *player = window.findChild<SoundPlayer *>();
    QVERIFY(player);
    emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:play/0")));
    const QString said = window.statusBar()->currentMessage();
    if (player->isPlaying()) {
        QCOMPARE(said, QStringLiteral("Playing the sound"));
        emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:stop")));
        QVERIFY(!player->isPlaying());
        QCOMPARE(window.statusBar()->currentMessage(), QStringLiteral("Stopped"));
        // Moving to another file stops it too.
        emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:play/0")));
        QVERIFY(player->isPlaying());
        showDecoded(window, browser(window)->topLevelItem(0));
        QVERIFY(!player->isPlaying());
    } else {
        QCOMPARE(said, QStringLiteral("There is no audio output to play it on"));
    }
    // A link to a sound that is not there does nothing.
    emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:play/7")));
    QVERIFY(!player->isPlaying());
}

void TestMainWindow::aModulesInstrumentsCanEachBePlayed() {
    // A four-channel module of one pattern and two silent instruments,
    // "lead" and an unnamed one, each 4,000 bytes: half a second at C-2.
    QByteArray module(1084, '\0');
    module.replace(0, 4, "tune");
    module.replace(20, 4, "lead");
    for (int at : {20, 50}) {
        module[at + 22] = char(2000 >> 8);
        module[at + 23] = char(2000 & 0xFF);
        module[at + 25] = 64;
    }
    module[950] = 1;
    module.replace(1080, 4, "M.K.");
    module += QByteArray(1024 + 2 * 4000, '\0');

    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("modules.adf"));
    const QString host = dir.filePath(QStringLiteral("mod.tune"));
    writeFile(host, module);
    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {host}), 1);
    QTreeWidgetItem *row = childNamed(browser(window)->topLevelItem(0), QStringLiteral("mod.tune"));
    QVERIFY(row);

    QTextBrowser *view = showDecoded(window, row);
    QVERIFY(view);
    const QString text = view->toPlainText();
    QVERIFY2(text.contains(QStringLiteral("Sample 1, lead: 0.48 seconds at")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("Sample 2: 0.48 seconds at")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("8,287")) || text.contains(QStringLiteral("8287")),
             qPrintable(text));
    QVERIFY(view->toHtml().contains(QStringLiteral("ade-decoded:play/1")));
    // And the song: one pattern at speed 6 and tempo 125, 7.68 seconds.
    QVERIFY2(text.contains(QStringLiteral("Play the song")) && text.contains(QStringLiteral("0:08")),
             qPrintable(text));

    auto *player = window.findChild<SoundPlayer *>();
    QVERIFY(player);
    emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:song")));
    if (player->isPlaying()) {
        QVERIFY(player->isPlayingSong());
        QVERIFY2(window.statusBar()->currentMessage().startsWith(QStringLiteral("Playing the song: 0:0")) &&
                     window.statusBar()->currentMessage().endsWith(QStringLiteral(" of 0:08")),
                 qPrintable(window.statusBar()->currentMessage()));
        // It is rendered as it plays: some of it soon, not all at once.
        QTRY_VERIFY_WITH_TIMEOUT(player->songSeconds() > 0.0, 3000);
        QVERIFY(player->songSeconds() < 7.68);
        // And a slider in the status bar says how far, moving as it goes,
        // with the time beside it.
        auto *position = window.findChild<QSlider *>(QStringLiteral("songPosition"));
        auto *time = window.findChild<QLabel *>(QStringLiteral("songTime"));
        QVERIFY(position && time);
        QVERIFY(position->isVisibleTo(&window));
        QVERIFY2(time->text().endsWith(QStringLiteral(" / 0:08")), qPrintable(time->text()));
        const int first = position->value();
        QTRY_VERIFY_WITH_TIMEOUT(position->value() > first, 3000);
        QVERIFY(position->value() < 500);
        // Moved, it plays from there: half way is 3.84 seconds in.
        position->setValue(500);
        emit position->sliderReleased();
        QVERIFY(player->isPlayingSong());
        QVERIFY2(player->songSeconds() >= 3.8 && player->songSeconds() < 4.5,
                 qPrintable(QString::number(player->songSeconds())));
        QVERIFY2(window.statusBar()->currentMessage().startsWith(QStringLiteral("Playing the song: 0:0")),
                 qPrintable(window.statusBar()->currentMessage()));
        QVERIFY(position->value() >= 495);
        emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:stop")));
        QVERIFY(!player->isPlaying());
        QVERIFY(!position->isVisibleTo(&window));
        QCOMPARE(window.statusBar()->currentMessage(), QStringLiteral("Stopped"));
    } else {
        QCOMPARE(window.statusBar()->currentMessage(),
                 QStringLiteral("There is no audio output to play it on"));
    }

    emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:play/1")));
    if (player->isPlaying()) {
        QCOMPARE(window.statusBar()->currentMessage(), QStringLiteral("Playing sample 2"));
        // Another instrument stops the first and plays.
        emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:play/0")));
        QVERIFY(player->isPlaying());
        QCOMPARE(window.statusBar()->currentMessage(), QStringLiteral("Playing sample 1, lead"));
        emit view->anchorClicked(QUrl(QStringLiteral("ade-decoded:stop")));
        QVERIFY(!player->isPlaying());
    } else {
        QCOMPARE(window.statusBar()->currentMessage(),
                 QStringLiteral("There is no audio output to play it on"));
    }
}

void TestMainWindow::filesOnceDataAreNamedInTheTreeAndTheDecodedView() {
    // F-040: an IFF file of a type ADE does not read, and an OctaMED module,
    // named in the Kind column and tooltip and said in the Decoded tab.
    // Split, as a hex escape runs on through every hex digit after it.
    QByteArray echo("FORM\0\0\0\x08"
                    "ECHO"
                    "\x01\x02\x03\x04",
                    16);
    QByteArray med("MMD0");
    med += QByteArray(60, '\0');
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("named.adf"));
    const QString echoPath = dir.filePath(QStringLiteral("zm"));
    const QString medPath = dir.filePath(QStringLiteral("mod.tune"));
    writeFile(echoPath, echo);
    writeFile(medPath, med);
    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0), {echoPath, medPath}), 2);
    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QTreeWidgetItem *iff = childNamed(root, QStringLiteral("zm"));
    QTreeWidgetItem *mod = childNamed(root, QStringLiteral("mod.tune"));
    QVERIFY(iff && mod);
    QCOMPARE(iff->text(tree::ColKind), QStringLiteral("an IFF file (ECHO)"));
    QCOMPARE(mod->text(tree::ColKind), QStringLiteral("music (OctaMED module)"));
    QVERIFY2(iff->toolTip(0).endsWith(QStringLiteral("an IFF file (ECHO)")),
             qPrintable(iff->toolTip(0)));

    QTextBrowser *view = showDecoded(window, iff);
    QVERIFY(view);
    QVERIFY2(view->toPlainText().contains(QStringLiteral("an IFF file (ECHO), which ADE names")),
             qPrintable(view->toPlainText()));
    showDecoded(window, mod);
    QVERIFY2(view->toPlainText().contains(QStringLiteral("music (OctaMED module), which ADE names")),
             qPrintable(view->toPlainText()));

    // An AMOS sprite bank (Stage 3): one 16 × 2 sprite of one plane, and
    // its palette, colour 1 white.
    QByteArray bank("AmSp\0\x01", 6);
    for (quint16 v : {1, 2, 1, 0, 0}) bank += char(v >> 8), bank += char(v & 0xFF);
    bank += QByteArray(4, char(0xAA));
    for (int c = 0; c < 32; ++c) bank += c == 1 ? QByteArray("\x0F\xFF", 2) : QByteArray(2, '\0');
    const QString bankPath = dir.filePath(QStringLiteral("hero.abk"));
    writeFile(bankPath, bank);
    QCOMPARE(window.addFiles(root, {bankPath}), 1);
    QTreeWidgetItem *amos = childNamed(browser(window)->topLevelItem(0), QStringLiteral("hero.abk"));
    QVERIFY(amos);
    QCOMPARE(amos->text(tree::ColKind), QStringLiteral("an AMOS sprite bank (1 sprite)"));
    showDecoded(window, amos);
    const QString text = view->toPlainText();
    QVERIFY2(text.contains(QStringLiteral("An AMOS sprite bank (1 sprite)")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("16 × 2, 1 plane,")), qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("$fff")), qPrintable(text));
}

void TestMainWindow::aSongIsConvertedToWhatTheDeviceTakes() {
    const qint16 stereo[] = {16384, -16384, 32767, 0};
    QAudioFormat format;
    format.setSampleRate(48000);
    // Stereo 16-bit: as it is.
    format.setChannelCount(2);
    format.setSampleFormat(QAudioFormat::Int16);
    QByteArray out = SoundPlayer::fromStereo(stereo, 2, format);
    QCOMPARE(out, QByteArray(reinterpret_cast<const char *>(stereo), sizeof stereo));
    // One channel: left and right mixed.
    format.setChannelCount(1);
    out = SoundPlayer::fromStereo(stereo, 2, format);
    QCOMPARE(out.size(), 4);
    qint16 v;
    std::memcpy(&v, out.constData(), 2);
    QCOMPARE(v, qint16(0));
    std::memcpy(&v, out.constData() + 2, 2);
    QCOMPARE(v, qint16(16384));
    // Four channels of floats: left, right, and two silent.
    format.setChannelCount(4);
    format.setSampleFormat(QAudioFormat::Float);
    out = SoundPlayer::fromStereo(stereo, 1, format);
    QCOMPARE(out.size(), 16);
    float f[4];
    std::memcpy(f, out.constData(), 16);
    QCOMPARE(f[0], 0.5f);
    QCOMPARE(f[1], -0.5f);
    QCOMPARE(f[2], 0.0f);
    QCOMPARE(f[3], 0.0f);
    QVERIFY(SoundPlayer::fromStereo(stereo, 0, format).isEmpty());
}

void TestMainWindow::aFileTheDecodedViewDoesNotKnowSaysWhatItDoes() {
    MainWindow window;
    window.openImage(m_image);
    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QTreeWidgetItem *startup = childNamed(root, QStringLiteral("startup"));
    QVERIFY(startup);
    QTextBrowser *view = showDecoded(window, startup);
    QVERIFY(view);
    QVERIFY2(view->toPlainText().contains(QStringLiteral("system-configuration")),
             qPrintable(view->toPlainText()));
    // The disk's own row is not a file, and says how to get one.
    showDecoded(window, root);
    QVERIFY2(view->toPlainText().startsWith(QStringLiteral("Select a file")),
             qPrintable(view->toPlainText()));
}

// A disk whose root's hash table leads back to the root (IMP-015). Seven
// corpus disks do it, under the volume's name. The row is kept and marked,
// and is never a folder: opened, it would list the disk inside itself.
void TestMainWindow::theVolumeListedInItsOwnTableIsMarkedAndCannotBeOpened() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("echo.adf"));
    QFile file(disk);
    QVERIFY(file.open(QIODevice::ReadWrite));
    QByteArray bytes = file.readAll();
    constexpr int Root = 880 * 512;
    const auto put = [&bytes](int at, quint32 v) {
        bytes[at] = static_cast<char>(v >> 24);
        bytes[at + 1] = static_cast<char>(v >> 16);
        bytes[at + 2] = static_cast<char>(v >> 8);
        bytes[at + 3] = static_cast<char>(v);
    };
    put(Root + 24, 880);
    // The normal checksum: the block's longs sum to zero.
    put(Root + 20, 0);
    quint32 sum = 0;
    for (int at = Root; at < Root + 512; at += 4) {
        sum += (quint32(quint8(bytes[at])) << 24) | (quint32(quint8(bytes[at + 1])) << 16) |
               (quint32(quint8(bytes[at + 2])) << 8) | quint32(quint8(bytes[at + 3]));
    }
    put(Root + 20, 0u - sum);
    file.seek(0);
    file.write(bytes);
    file.close();

    MainWindow window;
    window.openImage(disk);
    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QVERIFY(root);
    QTreeWidgetItem *echo = childNamed(root, QStringLiteral("Work"));
    QVERIFY2(echo, "the row is kept: it is on the disk");
    QCOMPARE(echo->text(1), QStringLiteral("volume"));
    QVERIFY(!echo->data(0, tree::RoleIsDir).toBool());
    QVERIFY(echo->childIndicatorPolicy() != QTreeWidgetItem::ShowIndicator);
    QVERIFY(!echo->toolTip(0).isEmpty());
}

// Deleting and renaming in the window (F-031).
void TestMainWindow::aDiskIsRepairedFromTheDiskMenuAndUndoneInOneStep() {
    // A cleared bitmap flag, the commonest damage in the corpus: ADE refuses
    // to write to the disk until it is repaired.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("mend.adf"));
    QByteArray bytes = readAll(disk);
    QCOMPARE(bytes.size(), 901120);
    const int root = 880 * 512;
    auto putLong = [&bytes](int at, quint32 v) {
        for (int i = 0; i < 4; ++i) bytes[at + i] = char(v >> (24 - 8 * i));
    };
    auto getLong = [&bytes](int at) {
        quint32 v = 0;
        for (int i = 0; i < 4; ++i) v = (v << 8) | quint8(bytes[at + i]);
        return v;
    };
    putLong(root + 512 - 200, 0);
    putLong(root + 20, 0);
    quint32 sum = 0;
    for (int at = root; at < root + 512; at += 4) sum += getLong(at);
    putLong(root + 20, quint32(0) - sum);
    writeFile(disk, bytes);

    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    QSignalSpy reported(&window, &MainWindow::reported);
    window.openImage(disk);
    auto *tree = browser(window);
    QTreeWidgetItem *row = tree->topLevelItem(0);
    tree->setCurrentItem(row, 0, QItemSelectionModel::ClearAndSelect);
    QAction *repair = nullptr;
    for (QAction *a : window.findChildren<QAction *>()) {
        if (a->text() == QStringLiteral("Re&pair disk")) repair = a;
    }
    QVERIFY(repair && repair->isEnabled());

    QCOMPARE(window.repairDisk(row), QStringLiteral("set the rootblock's bitmap-valid flag"));
    QCOMPARE(reported.count(), 1);
    QVERIFY(reported.at(0).at(0).toString().startsWith(QStringLiteral("Repair")));
    QVERIFY(window.makeFolder(tree->topLevelItem(0), QStringLiteral("Now allowed")));

    // Twice back: the folder, then the repair, which was one step.
    QVERIFY(window.undoEdit());
    QVERIFY(window.undoEdit());
    QVERIFY(!window.undoEdit());
    QVERIFY(!window.makeFolder(tree->topLevelItem(0), QStringLiteral("Refused again")));

    // A sound disk is left alone, and says so.
    const QString sound = blankDisk(dir, QStringLiteral("sound.adf"));
    window.openImage(sound);
    QTreeWidgetItem *second = tree->topLevelItem(1);
    QCOMPARE(window.repairDisk(second), QStringLiteral("nothing to repair"));
}

void TestMainWindow::rowsDroppedOnAFolderMoveAndAFormatAndWipesUndo() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("suite.adf"));
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray("a note"));
    const QString other = dir.filePath(QStringLiteral("other"));
    writeFile(other, QByteArray("another"));

    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    QStringList errors;
    connect(&window, &MainWindow::errorOccurred, [&errors](const QString &m) { errors << m; });
    window.openImage(disk);
    auto *tree = browser(window);
    QCOMPARE(window.addFiles(tree->topLevelItem(0), {note, other}), 2);
    QVERIFY(window.makeFolder(tree->topLevelItem(0), QStringLiteral("Box")));
    QTreeWidgetItem *root = tree->topLevelItem(0);

    // A drag that began in the tree is taken as rows, and files from
    // elsewhere still as files.
    QScopedPointer<QMimeData> mime(tree->mimeData({childNamed(root, QStringLiteral("Box"))}));
    QVERIFY(tree->wouldAccept(tree, mime.data()));

    // Both files dropped on the folder: moved, as one step.
    const QList<QTreeWidgetItem *> rows{childNamed(root, QStringLiteral("note")),
                                        childNamed(root, QStringLiteral("other"))};
    QCOMPARE(window.moveItems(childNamed(root, QStringLiteral("Box")), rows), 2);
    root = tree->topLevelItem(0);
    QVERIFY(!childNamed(root, QStringLiteral("note")));
    QTreeWidgetItem *box = childNamed(root, QStringLiteral("Box"));
    box->setExpanded(true);
    QVERIFY(childNamed(box, QStringLiteral("note")) && childNamed(box, QStringLiteral("other")));
    // Let go on itself, a pixel from where it started: nothing, silently.
    QCOMPARE(window.moveItems(box, {box}), 0);
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    // Into a folder inside itself: refused, and said.
    QVERIFY(window.makeFolder(box, QStringLiteral("Inner")));
    root = tree->topLevelItem(0);
    box = childNamed(root, QStringLiteral("Box"));
    box->setExpanded(true);
    QCOMPARE(window.moveItems(childNamed(box, QStringLiteral("Inner")), {box}), 0);
    QVERIFY2(!errors.isEmpty() && errors.last().contains(QStringLiteral("inside itself")),
             qPrintable(errors.join(QLatin1Char('\n'))));
    QVERIFY(window.undoEdit());
    QVERIFY(window.undoEdit());
    root = tree->topLevelItem(0);
    QVERIFY(childNamed(root, QStringLiteral("note")) && childNamed(root, QStringLiteral("other")));

    // Wiping free space asks first; no means nothing happens.
    QString asked;
    window.setWipeConfirmation([&asked](const QString &q) {
        asked = q;
        return false;
    });
    QCOMPARE(window.wipeDisk(root, true), QString());
    QVERIFY(asked.contains(QStringLiteral("recovered")));
    QVERIFY(window.wipeDisk(root, false).contains(QStringLiteral("file slack")));

    // Formatted: empty, renamed, and Undo brings it all back.
    QVERIFY(window.formatDisk(root, QStringLiteral("Fresh")));
    root = tree->topLevelItem(0);
    QCOMPARE(root->childCount(), 0);
    QVERIFY(window.undoEdit());
    root = tree->topLevelItem(0);
    QVERIFY(childNamed(root, QStringLiteral("note")));
}

void TestMainWindow::aDiskWhoseFreeBlocksHoldAGameAsksBeforeWriting() {
    // An empty volume with what a trackloader reads in blocks its bitmap
    // calls free (IMP-019): the window asks before writing, in those terms.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("game.adf"));
    QByteArray bytes = readAll(disk);
    for (int b = 882; b < 890; ++b) {
        bytes.replace(b * 512, 512, QByteArray(512, char(0x4E)));
        bytes[(b + 1) * 512 - 1] = 1;
    }
    writeFile(disk, bytes);
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray("a note"));

    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    QStringList errors;
    connect(&window, &MainWindow::errorOccurred, [&errors](const QString &m) { errors << m; });
    QStringList asked;
    bool answer = false;
    window.setFreeDataConfirmation([&asked, &answer](const QString &q) {
        asked << q;
        return answer;
    });
    bool wipeAsked = false;
    window.setWipeConfirmation([&wipeAsked](const QString &) {
        wipeAsked = true;
        return true;
    });
    window.openImage(disk);
    auto *tree = browser(window);
    QTreeWidgetItem *root = tree->topLevelItem(0);
    QVERIFY2(root->text(0).contains(QStringLiteral("a game behind an empty volume")),
             qPrintable(root->text(0)));

    // No: nothing is written, and nothing is reported as a failure.
    QCOMPARE(window.addFiles(root, {note}), 0);
    QVERIFY(!window.makeFolder(root, QStringLiteral("Box")));
    QCOMPARE(window.wipeDisk(root, true), QString());
    QCOMPARE(asked.size(), 3);
    QVERIFY2(asked.first().contains(QStringLiteral("8 blocks its bitmap calls free hold data")),
             qPrintable(asked.first()));
    QVERIFY(!wipeAsked);
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
    QVERIFY(!window.undoEdit());

    // Yes: written, and not asked again while the disk is open.
    answer = true;
    QCOMPARE(window.addFiles(root, {note}), 1);
    root = tree->topLevelItem(0);
    QVERIFY(childNamed(root, QStringLiteral("note")));
    QVERIFY(window.undoEdit());
    QVERIFY(window.makeFolder(tree->topLevelItem(0), QStringLiteral("Box")));
    QCOMPARE(asked.size(), 4);
    QVERIFY2(errors.isEmpty(), qPrintable(errors.join(QLatin1Char('\n'))));
}

void TestMainWindow::aDiskWithNothingToListSaysWhatItIs() {
    // A disk whose loader reads it directly has no volume, and "no rootblock
    // at block 880" explained none of the 1,166 corpus disks like it. The
    // row says what the disk is, a note beneath it says why there is
    // nothing to list, and the technical reason stays in the tooltip.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("data.adf"));
    QByteArray bytes = readAll(disk);
    // No bootblock and no rootblock: a data disk for another disk's loader.
    bytes.replace(0, 1024, QByteArray(1024, '\0'));
    bytes.replace(880 * 512, 512, QByteArray(512, char(0x4E)));
    writeFile(disk, bytes);

    MainWindow window;
    window.openImage(disk);
    auto *tree = browser(window);
    QTreeWidgetItem *root = tree->topLevelItem(0);
    QVERIFY(root);
    QVERIFY2(root->text(0).contains(QStringLiteral("a data disk for another disk's loader")),
             qPrintable(root->text(0)));
    QVERIFY(!root->text(0).contains(QStringLiteral("no rootblock")));
    QVERIFY2(root->toolTip(0).contains(QStringLiteral("no rootblock at block 880")),
             qPrintable(root->toolTip(0)));

    QCOMPARE(root->childCount(), 1);
    QTreeWidgetItem *note = root->child(0);
    QCOMPARE(note->text(0), QStringLiteral("Nothing to list here: the whole disk is in the Hex tab"));
    QVERIFY(note->toolTip(0).contains(QStringLiteral("usually the first disk of its set")));
    // The window speaking, not something on the disk: it cannot be selected
    // or dragged out.
    QVERIFY(!(note->flags() & Qt::ItemIsSelectable));
    QVERIFY(!(note->flags() & Qt::ItemIsDragEnabled));

    // An ordinary disk has no note.
    const QString blank = blankDisk(dir, QStringLiteral("blank.adf"));
    window.openImage(blank);
    QCOMPARE(tree->topLevelItem(1)->childCount(), 0);
}

void TestMainWindow::entriesAreRenamedAndDeletedAndUndoBringsThemBack() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("edit.adf"));
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray("a note"));
    const QString folder = dir.filePath(QStringLiteral("Box"));
    QVERIFY(QDir().mkpath(folder));
    writeFile(folder + QStringLiteral("/inside"), QByteArray("in the box"));

    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    auto *tree = browser(window);
    QTreeWidgetItem *root = tree->topLevelItem(0);
    QCOMPARE(window.addFiles(root, {note, folder}), 3);
    root = tree->topLevelItem(0);

    // The actions follow the selection: on for an entry, off for the disk.
    auto action = [&window](const QString &text) {
        for (QAction *a : window.findChildren<QAction *>()) {
            if (a->text() == text) return a;
        }
        return static_cast<QAction *>(nullptr);
    };
    QAction *del = action(QStringLiteral("&Delete"));
    QAction *ren = action(QStringLiteral("Re&name..."));
    QVERIFY(del && ren);
    tree->setCurrentItem(root, 0, QItemSelectionModel::ClearAndSelect);
    QVERIFY(!del->isEnabled() && !ren->isEnabled());
    QTreeWidgetItem *file = childNamed(root, QStringLiteral("note"));
    QVERIFY(file);
    tree->setCurrentItem(file, 0, QItemSelectionModel::ClearAndSelect);
    QVERIFY(del->isEnabled() && ren->isEnabled());

    // Rename.
    QVERIFY(window.renameItem(file, QStringLiteral("letter")));
    root = tree->topLevelItem(0);
    QVERIFY(!childNamed(root, QStringLiteral("note")));
    file = childNamed(root, QStringLiteral("letter"));
    QVERIFY(file);

    // Delete a file: no question, since Undo brings it back.
    QVERIFY(window.deleteItem(file));
    root = tree->topLevelItem(0);
    QVERIFY(!childNamed(root, QStringLiteral("letter")));

    // A folder that holds something is deleted only when the answer is yes.
    QString asked;
    window.setDeleteConfirmation([&asked](const QString &q) {
        asked = q;
        return false;
    });
    QTreeWidgetItem *box = childNamed(root, QStringLiteral("Box"));
    QVERIFY(box);
    QVERIFY(!window.deleteItem(box));
    QVERIFY(asked.contains(QStringLiteral("everything in it")));
    root = tree->topLevelItem(0);
    QVERIFY(childNamed(root, QStringLiteral("Box")));
    window.setDeleteConfirmation([](const QString &) { return true; });
    QVERIFY(window.deleteItem(childNamed(root, QStringLiteral("Box"))));
    root = tree->topLevelItem(0);
    QVERIFY(!childNamed(root, QStringLiteral("Box")));

    // One Undo brings the whole folder back, with what was in it.
    QVERIFY(window.undoEdit());
    root = tree->topLevelItem(0);
    box = childNamed(root, QStringLiteral("Box"));
    QVERIFY(box);
    tree->expandItem(box);
    QVERIFY(childNamed(box, QStringLiteral("inside")));
}

void TestMainWindow::oneDropIsOneUndo() {
    // IMP-014: dropping a folder of files took one Undo per file and folder.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("blank.adf"));
    QDir(dir.path()).mkpath(QStringLiteral("Folder"));
    for (int i = 0; i < 5; ++i) {
        writeFile(dir.filePath(QStringLiteral("Folder/f%1").arg(i)), "x");
    }
    writeFile(dir.filePath(QStringLiteral("loose.txt")), "y");

    MainWindow window;
    window.openImage(disk);
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("Earlier")));
    QCOMPARE(window.addFiles(browser(window)->topLevelItem(0),
                             {dir.filePath(QStringLiteral("Folder")),
                              dir.filePath(QStringLiteral("loose.txt"))}),
             7);
    QCOMPARE(browser(window)->topLevelItem(0)->childCount(), 3);

    QVERIFY(window.undoEdit());
    QTreeWidgetItem *root = browser(window)->topLevelItem(0);
    QCOMPARE(root->childCount(), 1);
    QVERIFY2(childNamed(root, QStringLiteral("Earlier")),
             "one Undo takes the whole drop and nothing before it");
    QVERIFY(window.redoEdit());
    QCOMPARE(browser(window)->topLevelItem(0)->childCount(), 3);
}

void TestMainWindow::saveOnAnOpenedDiskAsksThenKeepsTheOriginal() {
    // D-020: Save on a disk that was opened asks, then writes over it, keeping
    // the original beside it the first time.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("game.adf"));
    const QByteArray pristine = readAll(disk);
    MainWindow window;
    QStringList asked;
    bool answer = false;
    window.setSaveConfirmation([&](const QString &question) {
        asked << question;
        return answer;
    });
    window.openImage(disk);
    QVERIFY2(!window.saveImage(), "nothing edited, nothing to save");
    QVERIFY(asked.isEmpty());
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("Saves")));

    // Cancel: nothing is written anywhere.
    QVERIFY(!window.saveImage());
    QCOMPARE(asked.size(), 1);
    QVERIFY2(asked.first().contains(QStringLiteral("game.adf.orig")), qPrintable(asked.first()));
    QCOMPARE(readAll(disk), pristine);
    QVERIFY(!QFile::exists(disk + QStringLiteral(".orig")));
    QVERIFY(browser(window)->topLevelItem(0)->text(0).contains(QStringLiteral("unsaved")));

    // Save: the original is kept, then the disk is written over.
    answer = true;
    QVERIFY(window.saveImage());
    QCOMPARE(readAll(disk + QStringLiteral(".orig")), pristine);
    QVERIFY(readAll(disk) != pristine);
    ade::Image saved = ade::Image::open(disk);
    QCOMPARE(saved.list(ADE_WHOLE_IMAGE, saved.rootBlock()).count(), size_t(1));
    QVERIFY(!browser(window)->topLevelItem(0)->text(0).contains(QStringLiteral("unsaved")));
    QVERIFY(!window.windowTitle().startsWith(QLatin1Char('*')));

    // A second save asks again, says the original is already kept, and makes
    // no second backup.
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("More")));
    QVERIFY(window.saveImage());
    QCOMPARE(asked.size(), 3);
    QVERIFY2(asked.last().contains(QStringLiteral("already kept")), qPrintable(asked.last()));
    QVERIFY(!QFile::exists(disk + QStringLiteral(".orig-2")));
    QCOMPARE(readAll(disk + QStringLiteral(".orig")), pristine);
}

void TestMainWindow::aDiskMadeHereSavesWithoutAskingOrBackup() {
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("new.adf"));
    MainWindow window;
    int asked = 0;
    window.setSaveConfirmation([&](const QString &) {
        ++asked;
        return false;
    });
    window.openCreated(disk);
    QVERIFY(window.makeFolder(browser(window)->topLevelItem(0), QStringLiteral("Work")));
    QVERIFY(window.saveImage());
    QCOMPARE(asked, 0);
    QVERIFY(!QFile::exists(disk + QStringLiteral(".orig")));
    ade::Image saved = ade::Image::open(disk);
    QCOMPARE(saved.list(ADE_WHOLE_IMAGE, saved.rootBlock()).count(), size_t(1));
}

QTEST_MAIN(TestMainWindow)
#include "test_mainwindow.moc"

void TestMainWindow::deletedEntriesArePutBackInAnyOrder() {
    // F-012 in the window. A folder with a file in it, and a file beside it,
    // are deleted; asked for in the wrong order — the file inside before its
    // folder — all three still go back, as one step for Undo.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("putback.adf"));
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray("a note"));
    const QString folder = dir.filePath(QStringLiteral("Box"));
    QVERIFY(QDir().mkpath(folder));
    writeFile(folder + QStringLiteral("/inside"), QByteArray("in the box"));

    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.setDeleteConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    auto *tree = browser(window);
    QCOMPARE(window.addFiles(tree->topLevelItem(0), {note, folder}), 3);
    QTreeWidgetItem *root = tree->topLevelItem(0);
    QTreeWidgetItem *box = childNamed(root, QStringLiteral("Box"));
    QVERIFY(box);
    tree->expandItem(box);
    QTreeWidgetItem *inside = childNamed(box, QStringLiteral("inside"));
    QVERIFY(inside);
    const quint32 boxBlock = box->data(0, tree::RoleBlock).toUInt();
    const quint32 insideBlock = inside->data(0, tree::RoleBlock).toUInt();
    const quint32 noteBlock = childNamed(root, QStringLiteral("note"))->data(0, tree::RoleBlock).toUInt();

    QVERIFY(window.deleteItem(childNamed(tree->topLevelItem(0), QStringLiteral("note"))));
    QVERIFY(window.deleteItem(childNamed(tree->topLevelItem(0), QStringLiteral("Box"))));
    root = tree->topLevelItem(0);
    QCOMPARE(root->childCount(), 0);

    const QString said = window.putBackDeleted(root, {insideBlock, noteBlock, boxBlock});
    QVERIFY2(said.startsWith(QStringLiteral("Put back")) && !said.contains(QStringLiteral("stayed")),
             qPrintable(said));
    root = tree->topLevelItem(0);
    QVERIFY(childNamed(root, QStringLiteral("note")));
    box = childNamed(root, QStringLiteral("Box"));
    QVERIFY(box);
    tree->expandItem(box);
    QVERIFY(childNamed(box, QStringLiteral("inside")));

    // Putting back what is not deleted says why, and changes nothing.
    const QString again = window.putBackDeleted(tree->topLevelItem(0), {noteBlock});
    QVERIFY2(again.contains(QStringLiteral("stayed deleted")), qPrintable(again));

    // One Undo takes all three off again.
    QVERIFY(window.undoEdit());
    QCOMPARE(tree->topLevelItem(0)->childCount(), 0);
}

void TestMainWindow::aHardLinkIsMadeAndOutlivesItsOriginal() {
    // Make hard link beside a file; delete the file; the link keeps it, as
    // AmigaDOS's Delete promotes a link. One Undo brings the original back.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("links.adf"));
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray("a linked note"));

    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    auto *tree = browser(window);
    QCOMPARE(window.addFiles(tree->topLevelItem(0), {note}), 1);
    QTreeWidgetItem *file = childNamed(tree->topLevelItem(0), QStringLiteral("note"));
    QVERIFY(file);
    QVERIFY(window.makeLinkTo(file, QStringLiteral("alias")));
    QTreeWidgetItem *root = tree->topLevelItem(0);
    QVERIFY(childNamed(root, QStringLiteral("alias")));

    // A link to a link is refused, and says why.
    QString said;
    connect(&window, &MainWindow::errorOccurred, [&said](const QString &m) { said = m; });
    QVERIFY(!window.makeLinkTo(childNamed(root, QStringLiteral("alias")), QStringLiteral("again")));
    QVERIFY2(said.contains(QStringLiteral("itself a hard link")), qPrintable(said));

    QVERIFY(window.deleteItem(childNamed(tree->topLevelItem(0), QStringLiteral("note"))));
    root = tree->topLevelItem(0);
    QVERIFY(!childNamed(root, QStringLiteral("note")));
    QVERIFY2(childNamed(root, QStringLiteral("alias")), "the link took the file's place");
    QVERIFY(window.undoEdit());
    QVERIFY(childNamed(tree->topLevelItem(0), QStringLiteral("note")));
}

void TestMainWindow::aPartitionedDisksMapShowsItsPartitions() {
    // BUG-027: a device has no volume of its own, and its map once named the
    // partition table and called everything else unclaimed. Its legend must
    // name what is in its partitions — files, directories, rootblocks — and
    // the partition table itself.
    QScopedPointer<MainWindow> window(diskWindow(m_device));
    auto *legend = window->findChild<QLabel *>(QStringLiteral("mapLegend"));
    QVERIFY(legend);
    const QString text = legend->text();
    for (const char *region : {"file", "rootblock", "bitmap", "partition table"}) {
        QVERIFY2(text.contains(QString::fromLatin1(region)), qPrintable(text));
    }
    QVERIFY2(text.contains(QStringLiteral("blocks used")), qPrintable(text));
}

void TestMainWindow::aPartitionIsShownAndMappedOnItsOwn() {
    // A partition's row shows it as a floppy's row shows the floppy: its
    // bytes from its own start, mapped in its own blocks. And anything in it
    // is picked out on that map, where on the whole disk's a block number
    // names an entry in every partition that has one (BUG-034).
    QTemporaryDir dir;
    const QString path = dir.filePath(QStringLiteral("two.hdf"));
    const AdePartitionSpec specs[2] = {{"DH0", 4, nullptr, nullptr},
                                       {"DH1", 4, nullptr, nullptr}};
    QCOMPARE(ade_create_partitioned_blocks(path.toLocal8Bit().constData(), 16, specs, 2, nullptr,
                                           2048, nullptr),
             ADE_OK);
    MainWindow window;
    window.resize(1200, 700);
    window.show();
    window.openImage(path);
    auto *tree = browser(window);
    // Alike, so each partition's folder has the same block number.
    QVERIFY(window.makeFolder(tree->topLevelItem(0)->child(0), QStringLiteral("Box")));
    QVERIFY(window.makeFolder(tree->topLevelItem(0)->child(1), QStringLiteral("Box")));
    QTreeWidgetItem *disk = tree->topLevelItem(0);
    auto *map = window.findChild<MapView *>(QStringLiteral("map"));
    auto *hex = window.findChild<HexPane *>(QStringLiteral("hex"));
    QVERIFY(map && hex);

    // The disk's row: the whole disk in its 512-byte blocks, its RDSK first.
    select(window, disk);
    QApplication::processEvents();
    QCOMPARE(map->blockCount(), quint64(16) * 2048);
    QCOMPARE(map->blockSize(), 512u);
    QCOMPARE(hex->lineCount(), 16 * 1024 * 1024 / hexview::BytesPerLine);
    QVERIFY2(hex->lineText(0).contains(QStringLiteral("RDSK")), qPrintable(hex->lineText(0)));

    // DH1's row: DH1 alone, from its boot block, in its 2 KB blocks.
    select(window, disk->child(1));
    QApplication::processEvents();
    QCOMPARE(map->blockCount(), quint64(2048));
    QCOMPARE(map->blockSize(), 2048u);
    QCOMPARE(hex->lineCount(), 4 * 1024 * 1024 / hexview::BytesPerLine);
    QVERIFY2(hex->lineText(0).contains(QStringLiteral("DOS")), qPrintable(hex->lineText(0)));
    // A cell of its map is one of its blocks: block 1024, its rootblock, is
    // 2 MB into it.
    emit map->blockChosen(1024);
    QApplication::processEvents();
    QCOMPARE(hex->verticalScrollBar()->value(), 1024 * 2048 / hexview::BytesPerLine);

    // Its folder is picked out once, on its own partition's map.
    QTreeWidgetItem *box = childNamed(disk->child(1), QStringLiteral("Box"));
    QVERIFY(box);
    select(window, box);
    QApplication::processEvents();
    QCOMPARE(map->blockCount(), quint64(2048));
    QCOMPARE(map->highlightedBlocks(), quint64(1));

    // Disk information on a partition is the partition's: its size, its
    // filesystem — not the partition table read as a bootblock.
    QAction *info = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("Disk &information"))) info = item;
        }
    }
    QVERIFY(info);
    QString title;
    QString text;
    select(window, disk->child(1));
    QApplication::processEvents();
    QTimer::singleShot(0, &window, [&title, &text] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        if (!dialog) return;
        title = dialog->windowTitle();
        if (auto *browser = dialog->findChild<QTextBrowser *>()) text = browser->toPlainText();
        dialog->reject();
    });
    info->trigger();
    QCOMPARE(title, QStringLiteral("Disk information — two.hdf, DH1"));
    QVERIFY2(text.contains(QStringLiteral("Partition DH1: 4 MB in blocks of 2048 bytes")),
             qPrintable(text));
    QVERIFY2(text.contains(QStringLiteral("Formatted as")), qPrintable(text));
}

void TestMainWindow::aPartitionsLostFilesAreItsOwnAndGoBack() {
    // Files dropped on a partition and deleted there are that partition's
    // lost files: Recover lost files on another partition finds none, on
    // this one finds them, and they go back where they were.
    QTemporaryDir dir;
    const QString path = dir.filePath(QStringLiteral("two.hdf"));
    const AdePartitionSpec specs[2] = {{"DH0", 4, nullptr, nullptr},
                                       {"DH1", 4, nullptr, nullptr}};
    QCOMPARE(ade_create_partitioned(path.toLocal8Bit().constData(), 16, specs, 2, "ofs", nullptr),
             ADE_OK);
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray(3000, 'n'));

    MainWindow window;
    window.setDiscardConfirmation([](const QString &) { return true; });
    window.setDeleteConfirmation([](const QString &) { return true; });
    QStringList said;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&said](const QString &message) { said << message; });
    window.openImage(path);
    QAction *recover = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("Recover"))) recover = item;
        }
    }
    QVERIFY(recover);
    auto *tree = browser(window);
    QCOMPARE(window.addFiles(tree->topLevelItem(0)->child(1), {note}), 1);
    QTreeWidgetItem *dropped = childNamed(tree->topLevelItem(0)->child(1), QStringLiteral("note"));
    QVERIFY2(dropped, "dropped into DH1");
    QVERIFY(!childNamed(tree->topLevelItem(0)->child(0), QStringLiteral("note")));
    const quint32 block = dropped->data(0, tree::RoleBlock).toUInt();
    QVERIFY(window.deleteItem(dropped));
    QVERIFY(!childNamed(tree->topLevelItem(0)->child(1), QStringLiteral("note")));

    // DH0 has lost nothing, and says so by name.
    select(window, tree->topLevelItem(0)->child(0));
    QApplication::processEvents();
    recover->trigger();
    QVERIFY2(!said.isEmpty() && said.last().contains(QStringLiteral("two.hdf, DH0")),
             qPrintable(said.join(QStringLiteral(" | "))));

    // DH1 lists the one file, under its own name.
    QString title;
    int rows = -1;
    select(window, tree->topLevelItem(0)->child(1));
    QApplication::processEvents();
    QTimer::singleShot(0, &window, [&title, &rows] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        if (!dialog) return;
        title = dialog->windowTitle();
        if (auto *table = dialog->findChild<QTreeWidget *>()) rows = table->topLevelItemCount();
        dialog->reject();
    });
    recover->trigger();
    QCOMPARE(title, QStringLiteral("Lost files — two.hdf, DH1"));
    QCOMPARE(rows, 1);

    // And it goes back into DH1.
    const QString back = window.putBackDeleted(tree->topLevelItem(0)->child(1), {block});
    QVERIFY2(back.startsWith(QStringLiteral("Put back")), qPrintable(back));
    QVERIFY(childNamed(tree->topLevelItem(0)->child(1), QStringLiteral("note")));
    QVERIFY(!childNamed(tree->topLevelItem(0)->child(0), QStringLiteral("note")));
}

void TestMainWindow::thePartitionTableShowsTheDiskWholeAndEditsIt() {
    // Disk ▸ Partitions ▸ Partition table…: the disk in order — the table's
    // own cylinders, each partition, the unused space — and the table's edits
    // made from its rows.
    QTemporaryDir dir;
    const QString path = dir.filePath(QStringLiteral("table.hdf"));
    const AdePartitionSpec specs[2] = {{"DH0", 4, nullptr, nullptr},
                                       {"DH1", 4, "ofs", nullptr}};
    QCOMPARE(ade_create_partitioned(path.toLocal8Bit().constData(), 16, specs, 2, nullptr, nullptr),
             ADE_OK);
    MainWindow window;
    window.setDeleteConfirmation([](const QString &) { return true; });
    window.openImage(path);
    auto *tree = browser(window);

    // 32 blocks a cylinder: 16 MB is 1,024 of them, 4 MB 256.
    const QVector<MainWindow::TableRow> rows = window.partitionTable(tree->topLevelItem(0));
    QCOMPARE(rows.size(), 4);
    QCOMPARE(rows[0].partition, MainWindow::TableRow::TableOwn);
    QCOMPARE(rows[0].cells[3], QStringLiteral("0–1"));
    QCOMPARE(rows[1].partition, 0);
    QCOMPARE(rows[1].cells.mid(0, 1), QStringList{QStringLiteral("DH0")});
    QVERIFY2(rows[1].cells[2].contains(QStringLiteral("FFS")), qPrintable(rows[1].cells[2]));
    QCOMPARE(rows[1].cells[3], QStringLiteral("2–257"));
    QCOMPARE(rows[1].cells[4], QStringLiteral("4 MB"));
    QCOMPARE(rows[1].cells[5], QStringLiteral("8192 × 512"));
    QCOMPARE(rows[1].cells[6], QStringLiteral("priority 0"));
    QCOMPARE(rows[2].partition, 1);
    QVERIFY2(rows[2].cells[2].contains(QStringLiteral("OFS")), qPrintable(rows[2].cells[2]));
    QCOMPARE(rows[2].cells[3], QStringLiteral("258–513"));
    QCOMPARE(rows[2].cells[6], QStringLiteral("—"));
    QCOMPARE(rows[3].partition, MainWindow::TableRow::Unused);
    QCOMPARE(rows[3].cells[3], QStringLiteral("514–1023"));
    QCOMPARE(rows[3].cells[4], QStringLiteral("7.97 MB"));
    // A floppy has none.
    QVERIFY(window.partitionTable(nullptr).isEmpty());

    // In the dialog: DH1 chosen and deleted from its row, the table drawn
    // again with its space unused.
    select(window, tree->topLevelItem(0));
    QApplication::processEvents();
    int before = -1;
    int after = -1;
    bool renameOffOnUnused = false;
    QString unused;
    QString missing;
    QTimer::singleShot(0, &window, [&] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        if (!dialog) {
            missing = QStringLiteral("no dialog");
            return;
        }
        auto *table = dialog->findChild<QTreeWidget *>(QStringLiteral("partitionTable"));
        auto *rename = dialog->findChild<QPushButton *>(QStringLiteral("partitionTable:Rename"));
        auto *remove = dialog->findChild<QPushButton *>(QStringLiteral("partitionTable:Delete"));
        if (!table || !rename || !remove) {
            missing = QStringLiteral("table %1 rename %2 delete %3")
                          .arg(table != nullptr).arg(rename != nullptr).arg(remove != nullptr);
            dialog->reject();
            return;
        }
        before = table->topLevelItemCount();
        const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
        if (!shots.isEmpty()) {
            table->setCurrentItem(table->topLevelItem(1));
            dialog->grab().save(shots + QStringLiteral("/partition-table.png"));
        }
        table->setCurrentItem(table->topLevelItem(3));
        renameOffOnUnused = !rename->isEnabled();
        table->setCurrentItem(table->topLevelItem(2));
        remove->click();
        after = table->topLevelItemCount();
        unused = table->topLevelItem(after - 1)->text(3);
        dialog->reject();
    });
    QAction *open = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (!item->menu()) continue;
            for (QAction *sub : item->menu()->actions()) {
                if (sub->text().contains(QStringLiteral("Partition &table"))) open = sub;
            }
        }
    }
    QVERIFY(open);
    QVERIFY(open->isEnabled());
    open->trigger();
    QVERIFY2(missing.isEmpty(), qPrintable(missing));
    QCOMPARE(before, 4);
    QVERIFY2(renameOffOnUnused, "Rename is for a partition, not unused space");
    QCOMPARE(after, 3);
    QCOMPARE(unused, QStringLiteral("258–1023"));
    QCOMPARE(tree->topLevelItem(0)->childCount(), 1);
}

void TestMainWindow::entriesMoveAndAPartitionIsWipedInsideIt() {
    // A move by drag stays inside its partition, and one into another
    // partition is refused with the reason; a wipe asks about that partition
    // by name and changes only it.
    QTemporaryDir dir;
    const QString path = dir.filePath(QStringLiteral("move.hdf"));
    const AdePartitionSpec specs[2] = {{"DH0", 4, nullptr, nullptr},
                                       {"DH1", 4, nullptr, nullptr}};
    QCOMPARE(ade_create_partitioned(path.toLocal8Bit().constData(), 16, specs, 2, nullptr, nullptr),
             ADE_OK);
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray(2000, 'x'));
    MainWindow window;
    QStringList errors;
    QObject::connect(&window, &MainWindow::errorOccurred, &window,
                     [&errors](const QString &message) { errors << message; });
    window.openImage(path);
    auto *tree = browser(window);
    const auto part = [tree](int i) { return tree->topLevelItem(0)->child(i); };
    QVERIFY(window.makeFolder(part(1), QStringLiteral("Box")));
    QCOMPARE(window.addFiles(part(1), {note}), 1);
    QVERIFY(window.makeFolder(part(0), QStringLiteral("Elsewhere")));

    // Into DH0's folder: refused, and nothing moves.
    QCOMPARE(window.moveItems(childNamed(part(0), QStringLiteral("Elsewhere")),
                              {childNamed(part(1), QStringLiteral("note"))}),
             0);
    QVERIFY2(!errors.isEmpty() && errors.last().contains(QStringLiteral("another partition")),
             qPrintable(errors.join(QStringLiteral(" | "))));
    QVERIFY(childNamed(part(1), QStringLiteral("note")));

    // Into DH1's own folder: moved.
    QCOMPARE(window.moveItems(childNamed(part(1), QStringLiteral("Box")),
                              {childNamed(part(1), QStringLiteral("note"))}),
             1);
    QVERIFY(!childNamed(part(1), QStringLiteral("note")));
    QTreeWidgetItem *box = childNamed(part(1), QStringLiteral("Box"));
    tree->expandItem(box);
    QVERIFY(childNamed(box, QStringLiteral("note")));

    // A wipe of DH1 asks about DH1, by name.
    QString asked;
    window.setWipeConfirmation([&asked](const QString &q) {
        asked = q;
        return true;
    });
    const QString wiped = window.wipeDisk(part(1), true);
    QVERIFY2(!wiped.isEmpty(), qPrintable(errors.join(QStringLiteral(" | "))));
    QVERIFY2(asked.contains(QStringLiteral("move.hdf, DH1")), qPrintable(asked));
    QVERIFY(childNamed(part(0), QStringLiteral("Elsewhere")));
}

void TestMainWindow::aPartitionADECannotReadIsFormattedFromTheWindow() {
    // IMP-032: a partition with no volume ADE can read — here, never
    // formatted — offers Format, says what it means, and is formatted.
    QTemporaryDir dir;
    const QString path = dir.filePath(QStringLiteral("blank.hdf"));
    const AdePartitionSpec specs[2] = {{"DH0", 4, nullptr, nullptr},
                                       {"DH1", 4, "ofs", nullptr}};
    QCOMPARE(ade_create_partitioned(path.toLocal8Bit().constData(), 16, specs, 2, nullptr, nullptr),
             ADE_OK);
    {
        // DH1 is cylinders 258 to 513 of 32 blocks: its volume zeroed.
        QFile file(path);
        QVERIFY(file.open(QIODevice::ReadWrite));
        file.seek(qint64(258) * 32 * 512);
        file.write(QByteArray(4 * 1024 * 1024, '\0'));
    }
    MainWindow window;
    window.openImage(path);
    auto *tree = browser(window);
    QTreeWidgetItem *dh1 = tree->topLevelItem(0)->child(1);
    QVERIFY2(dh1->text(0).contains(QStringLiteral("no AmigaDOS volume")), qPrintable(dh1->text(0)));
    select(window, dh1);
    QApplication::processEvents();
    QAction *format = nullptr;
    for (QAction *top : window.menuBar()->actions()) {
        if (!top->text().contains(QStringLiteral("Disk"))) continue;
        for (QAction *item : top->menu()->actions()) {
            if (item->text().contains(QStringLiteral("&Format"))) format = item;
        }
    }
    QVERIFY(format);
    QVERIFY2(format->isEnabled(), "offered on a partition ADE cannot read");

    QString says;
    QStringList types;
    QTimer::singleShot(0, &window, [&says, &types] {
        auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        if (!dialog) return;
        if (auto *label = dialog->findChild<QLabel *>(QStringLiteral("formatSays"))) {
            says = label->text();
        }
        if (auto *type = dialog->findChild<QComboBox *>(QStringLiteral("formatType"))) {
            for (int i = 0; i < type->count(); ++i) types << type->itemText(i);
        }
        dialog->accept();
    });
    format->trigger();
    QVERIFY2(says.contains(QStringLiteral("cannot read")) && says.contains(QStringLiteral("DOS\\0")),
             qPrintable(says));
    QVERIFY2(!types.isEmpty() && types.first() == QStringLiteral("The one its table names"),
             qPrintable(types.join(QStringLiteral(", "))));

    // Accepted with the filesystem its table names: DH1 is a volume now.
    dh1 = tree->topLevelItem(0)->child(1);
    QVERIFY2(dh1->text(0).contains(QStringLiteral("\"DH1\"")), qPrintable(dh1->text(0)));
    QVERIFY(window.makeFolder(dh1, QStringLiteral("Box")));
    QVERIFY(childNamed(tree->topLevelItem(0)->child(1), QStringLiteral("Box")));
}

void TestMainWindow::theTreeSaysMoreAtAGlance() {
    // F-039, Phase 7 stage 1: drive icons, readable sizes, a quieter disk
    // row, fixed-width columns, an unsaved mark and an empty-tree hint.
    QTemporaryDir dir;
    MainWindow window;
    window.resize(1000, 600);
    window.show();
    window.setDiscardConfirmation([](const QString &) { return true; });
    auto *tree = browser(window);

    // Empty: the tree says what to do, and draws it.
    QCOMPARE(tree->topLevelItemCount(), 0);
    QVERIFY(ImageTree::emptyHint().contains(QStringLiteral("Drop")));
    const QImage empty = tree->viewport()->grab().toImage();
    QSet<QRgb> colours;
    for (int y = 0; y < empty.height(); y += 2) {
        for (int x = 0; x < empty.width(); x += 2) colours.insert(empty.pixel(x, y));
    }
    QVERIFY2(colours.size() > 1, "the hint is drawn on the empty tree");

    // A floppy with a small file, a larger one and a folder of two.
    const QString floppy = blankDisk(dir, QStringLiteral("glance.adf"));
    const QString small = dir.filePath(QStringLiteral("small"));
    const QString large = dir.filePath(QStringLiteral("large"));
    writeFile(small, QByteArray(300, 's'));
    writeFile(large, QByteArray(3000, 'l'));
    const QString box = dir.filePath(QStringLiteral("Box"));
    QVERIFY(QDir().mkpath(box));
    writeFile(box + QStringLiteral("/one"), QByteArray("1"));
    writeFile(box + QStringLiteral("/two"), QByteArray("2"));
    window.openImage(floppy);
    QTreeWidgetItem *root = tree->topLevelItem(0);

    // The disk row: its name is what is drawn bold, and nothing is unsaved.
    QCOMPARE(root->data(0, treerow::RoleNameLength).toInt(),
             int(QStringLiteral("glance.adf").size()));
    QVERIFY2(root->text(0).startsWith(QStringLiteral("glance.adf")), qPrintable(root->text(0)));
    QVERIFY(root->text(0).size() > QStringLiteral("glance.adf").size());
    QVERIFY(!root->data(0, treerow::RoleModified).toBool());
    QVERIFY(!root->icon(0).isNull());

    // Edited: marked; saved: not; undone past the save: marked again.
    QCOMPARE(window.addFiles(root, {small, large, box}), 5);
    root = tree->topLevelItem(0);
    QVERIFY(root->data(0, treerow::RoleModified).toBool());
    QVERIFY(window.saveImageAs(root, dir.filePath(QStringLiteral("saved.adf"))));
    root = tree->topLevelItem(0);
    QVERIFY(!root->data(0, treerow::RoleModified).toBool());

    // Sizes read as people read them; the exact count is in the tooltip and
    // the number is kept for sorting.
    QTreeWidgetItem *smallRow = childNamed(root, QStringLiteral("small"));
    QTreeWidgetItem *largeRow = childNamed(root, QStringLiteral("large"));
    QVERIFY(smallRow && largeRow);
    QCOMPARE(smallRow->text(tree::ColSize), QStringLiteral("300 bytes"));
    QVERIFY2(largeRow->text(tree::ColSize).contains(QStringLiteral("KB")),
             qPrintable(largeRow->text(tree::ColSize)));
    QVERIFY2(largeRow->toolTip(tree::ColSize).contains(QLocale().toString(3000)),
             qPrintable(largeRow->toolTip(tree::ColSize)));
    QCOMPARE(largeRow->data(tree::ColSize, tree::RoleSize).toULongLong(), 3000ull);

    // A folder says how much is in it once it is read.
    QTreeWidgetItem *boxRow = childNamed(root, QStringLiteral("Box"));
    QVERIFY(boxRow);
    tree->expandItem(boxRow);
    QApplication::processEvents();
    QCOMPARE(boxRow->text(tree::ColSize), QStringLiteral("2 items"));

    // Dates and protection in the fixed-width face.
    const QString fixed = QFontDatabase::systemFont(QFontDatabase::FixedFont).family();
    QCOMPARE(largeRow->font(tree::ColDate).family(), fixed);
    QCOMPARE(largeRow->font(tree::ColProtection).family(), fixed);

    // A partitioned disk: a hard-disk icon unlike the floppy's, partitions
    // named bold, and one ADE cannot read dimmed.
    const QString hard = dir.filePath(QStringLiteral("glance.hdf"));
    const AdePartitionSpec specs[2] = {{"DH0", 4, nullptr, nullptr}, {"DH1", 4, nullptr, nullptr}};
    QCOMPARE(ade_create_partitioned(hard.toLocal8Bit().constData(), 16, specs, 2, nullptr, nullptr),
             ADE_OK);
    {
        QFile file(hard);
        QVERIFY(file.open(QIODevice::ReadWrite));
        file.seek(qint64(258) * 32 * 512);
        file.write(QByteArray(4 * 1024 * 1024, '\0'));
    }
    window.openImage(hard);
    QTreeWidgetItem *disk = tree->topLevelItem(1);
    QVERIFY(!disk->icon(0).isNull());
    QVERIFY(disk->icon(0).cacheKey() != tree->topLevelItem(0)->icon(0).cacheKey());
    QCOMPARE(disk->child(0)->data(0, treerow::RoleNameLength).toInt(), 3);
    const QImage readable = disk->child(0)->icon(0).pixmap(16).toImage();
    const QImage unreadable = disk->child(1)->icon(0).pixmap(16).toImage();
    QVERIFY2(readable != unreadable, "a partition ADE cannot read is told apart");

    const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
    if (!shots.isEmpty()) {
        tree->expandItem(disk->child(0));
        QApplication::processEvents();
        tree->grab().save(shots + QStringLiteral("/tree-light.png"));
        QPalette dark;
        dark.setColor(QPalette::Window, QColor(37, 37, 38));
        dark.setColor(QPalette::Base, QColor(30, 30, 30));
        dark.setColor(QPalette::AlternateBase, QColor(40, 40, 42));
        dark.setColor(QPalette::Text, QColor(220, 220, 220));
        dark.setColor(QPalette::WindowText, QColor(220, 220, 220));
        dark.setColor(QPalette::Button, QColor(45, 45, 48));
        dark.setColor(QPalette::ButtonText, QColor(220, 220, 220));
        dark.setColor(QPalette::Highlight, QColor(38, 79, 120));
        dark.setColor(QPalette::HighlightedText, QColor(255, 255, 255));
        dark.setColor(QPalette::Link, QColor(90, 160, 255));
        tree->setPalette(dark);
        tree->grab().save(shots + QStringLiteral("/tree-dark.png"));
        QPalette light;
        light.setColor(QPalette::Base, QColor(255, 255, 255));
        light.setColor(QPalette::AlternateBase, QColor(245, 245, 245));
        light.setColor(QPalette::Text, QColor(20, 20, 20));
        light.setColor(QPalette::Highlight, QColor(48, 140, 198));
        light.setColor(QPalette::HighlightedText, QColor(255, 255, 255));
        light.setColor(QPalette::Link, QColor(0, 90, 200));
        light.setColor(QPalette::Window, QColor(239, 239, 239));
        tree->setPalette(light);
        tree->grab().save(shots + QStringLiteral("/tree-light.png"));
    }
}

void TestMainWindow::theTreeSortsChoosesColumnsAndMarksLinks() {
    // F-039, Phase 7 stage 2: a header click sorts — folders first, disks
    // where they were — columns are chosen and remembered, and a link
    // carries an arrow and says where it leads.
    QSettings().clear();
    QTemporaryDir dir;
    for (const auto &[name, size] : {std::pair{"a", 10}, {"b", 3000}, {"c", 500}}) {
        writeFile(dir.filePath(QString::fromLatin1(name)), QByteArray(size, 'x'));
    }
    QVERIFY(QDir().mkpath(dir.filePath(QStringLiteral("Zed"))));
    QVERIFY(QDir().mkpath(dir.filePath(QStringLiteral("Alpha"))));
    const QString first = blankDisk(dir, QStringLiteral("first.adf"));
    const QString second = blankDisk(dir, QStringLiteral("second.adf"));
    MainWindow window;
    window.openImage(first);
    window.openImage(second);
    auto *tree = browser(window);
    QStringList paths;
    for (const char *n : {"a", "b", "c", "Zed", "Alpha"}) paths << dir.filePath(QString::fromLatin1(n));
    QCOMPARE(window.addFiles(tree->topLevelItem(0), paths), 5);
    const auto names = [tree] {
        QStringList out;
        QTreeWidgetItem *root = tree->topLevelItem(0);
        for (int i = 0; i < root->childCount(); ++i) out << root->child(i)->text(tree::ColName);
        return out;
    };
    QCOMPARE(names(), (QStringList{"Alpha", "Zed", "a", "b", "c"}));

    auto *header = tree->header();
    header->setSortIndicator(tree::ColSize, Qt::AscendingOrder);
    QCOMPARE(names(), (QStringList{"Alpha", "Zed", "a", "c", "b"}));
    header->setSortIndicator(tree::ColSize, Qt::DescendingOrder);
    QCOMPARE(names(), (QStringList{"Zed", "Alpha", "b", "c", "a"}));
    QCOMPARE(tree->topLevelItem(0)->text(0).left(9), QStringLiteral("first.adf"));
    header->setSortIndicator(tree::ColName, Qt::DescendingOrder);
    QCOMPARE(names(), (QStringList{"Zed", "Alpha", "c", "b", "a"}));
    QCOMPARE(tree->topLevelItem(1)->text(0).left(10), QStringLiteral("second.adf"));
    header->setSortIndicator(tree::ColName, Qt::AscendingOrder);
    QVERIFY(childNamed(tree->topLevelItem(0), QStringLiteral("a"))->data(tree::ColDate, tree::RoleDate).isValid());

    // Kind and Blocks start hidden; shown, Blocks counts a file's blocks —
    // 3,000 bytes of FFS is six and a header — and the choice is kept.
    QVERIFY(tree->isColumnHidden(tree::ColKind) && tree->isColumnHidden(tree::ColBlocks));
    window.setColumnShown(tree::ColBlocks, true);
    window.setColumnShown(tree::ColKind, true);
    QTreeWidgetItem *b = childNamed(tree->topLevelItem(0), QStringLiteral("b"));
    QCOMPARE(b->text(tree::ColBlocks), QStringLiteral("7"));
    QVERIFY(!b->text(tree::ColKind).isEmpty());
    QCOMPARE(childNamed(tree->topLevelItem(0), QStringLiteral("Zed"))->text(tree::ColKind),
             QStringLiteral("folder"));
    {
        MainWindow again;
        QVERIFY(!browser(again)->isColumnHidden(tree::ColBlocks));
    }
    window.setColumnShown(tree::ColBlocks, false);
    window.setColumnShown(tree::ColKind, false);
    {
        MainWindow again;
        QVERIFY(browser(again)->isColumnHidden(tree::ColBlocks));
    }

    // A hard link: an arrow on its icon, and its target in the tooltip.
    QVERIFY(window.makeLinkTo(childNamed(tree->topLevelItem(0), QStringLiteral("b")),
                              QStringLiteral("to-b")));
    QTreeWidgetItem *link = childNamed(tree->topLevelItem(0), QStringLiteral("to-b"));
    QVERIFY(link);
    QVERIFY2(link->toolTip(tree::ColName).contains(QStringLiteral("hard link to b")),
             qPrintable(link->toolTip(tree::ColName)));
    const QImage plain = childNamed(tree->topLevelItem(0), QStringLiteral("b"))
                             ->icon(tree::ColName).pixmap(16).toImage();
    QVERIFY2(link->icon(tree::ColName).pixmap(16).toImage() != plain, "the arrow is drawn");
    QSettings().clear();
}

void TestMainWindow::theTreeBadgesHealthAndBarsSpace() {
    // A disk whose only damage is in DH1: DH1 carries the badge, DH0 none;
    // the disk counts it (BUG-037); and each row has a space bar.
    QTemporaryDir dir;
    const QString path = dir.filePath(QStringLiteral("hurt.hdf"));
    const AdePartitionSpec specs[2] = {{"DH0", 4, nullptr, nullptr}, {"DH1", 4, nullptr, nullptr}};
    QCOMPARE(ade_create_partitioned(path.toLocal8Bit().constData(), 16, specs, 2, nullptr, nullptr),
             ADE_OK);
    const QString note = dir.filePath(QStringLiteral("note"));
    writeFile(note, QByteArray(9000, 'n'));
    quint32 header = 0;
    {
        MainWindow window;
        window.openImage(path);
        auto *tree = browser(window);
        QCOMPARE(window.addFiles(tree->topLevelItem(0)->child(1), {note}), 1);
        header = childNamed(tree->topLevelItem(0)->child(1), QStringLiteral("note"))
                     ->data(0, tree::RoleBlock)
                     .toUInt();
        QVERIFY(window.saveImageAs(tree->topLevelItem(0), dir.filePath(QStringLiteral("filled.hdf"))));
    }
    {
        // DH1 starts at cylinder 258 of 32 blocks: its header's checksum broken.
        QFile file(dir.filePath(QStringLiteral("filled.hdf")));
        QVERIFY(file.open(QIODevice::ReadWrite));
        const qint64 at = (qint64(258) * 32 + header) * 512 + 20;
        file.seek(at);
        char c = 0;
        file.getChar(&c);
        file.seek(at);
        file.putChar(char(c ^ 0x5A));
    }
    MainWindow window;
    window.openImage(dir.filePath(QStringLiteral("filled.hdf")));
    auto *tree = browser(window);
    QTreeWidgetItem *disk = tree->topLevelItem(0);
    QTreeWidgetItem *dh0 = disk->child(0);
    QTreeWidgetItem *dh1 = disk->child(1);
    QVERIFY2(dh1->toolTip(0).contains(QStringLiteral("warning")), qPrintable(dh1->toolTip(0)));
    QVERIFY2(!dh0->toolTip(0).contains(QStringLiteral("Health")), qPrintable(dh0->toolTip(0)));
    QVERIFY2(disk->toolTip(0).contains(QStringLiteral("Health: 1 warning")), qPrintable(disk->toolTip(0)));
    QVERIFY2(disk->text(0).contains(QStringLiteral("1 finding")), qPrintable(disk->text(0)));
    QVERIFY2(dh0->icon(0).pixmap(16).toImage() != dh1->icon(0).pixmap(16).toImage(),
             "DH1 carries the badge");

    // Space: each partition's, and the disk's both together.
    const QVariantList u0 = dh0->data(0, treerow::RoleUsage).toList();
    const QVariantList u1 = dh1->data(0, treerow::RoleUsage).toList();
    const QVariantList all = disk->data(0, treerow::RoleUsage).toList();
    QCOMPARE(u0.size(), 2);
    QCOMPARE(u1.size(), 2);
    QCOMPARE(u1.at(1).toULongLong(), 4ull * 2048 - 2);
    QVERIFY(u1.at(0).toULongLong() > u0.at(0).toULongLong());
    QCOMPARE(all.at(1).toULongLong(), u0.at(1).toULongLong() + u1.at(1).toULongLong());
    QVERIFY2(dh1->toolTip(0).contains(QStringLiteral("% full")), qPrintable(dh1->toolTip(0)));
}

void TestMainWindow::timingOpenAndExpand() {
    const QString list = qEnvironmentVariable("ADE_GUI_TIMING");
    if (list.isEmpty()) QSKIP("ADE_GUI_TIMING names images to time");
    MainWindow window;
    window.resize(1200, 800);
    window.show();
    QElapsedTimer clock;
    clock.start();
    const QStringList paths = list.split(QLatin1Char(','));
    for (const QString &path : paths) window.openImage(path);
    QApplication::processEvents();
    const qint64 opened = clock.elapsed();
    auto *tree = browser(window);
    QList<QTreeWidgetItem *> pending;
    for (int i = 0; i < tree->topLevelItemCount(); ++i) pending << tree->topLevelItem(i);
    int rows = 0;
    while (!pending.isEmpty() && rows < 5000) {
        QTreeWidgetItem *item = pending.takeFirst();
        tree->expandItem(item);
        for (int c = 0; c < item->childCount(); ++c) {
            ++rows;
            if (item->child(c)->data(0, tree::RoleIsDir).toBool()) pending << item->child(c);
        }
    }
    QApplication::processEvents();
    const qint64 expanded = clock.elapsed() - opened;
    // Every row brought on screen once, a page at a time: the most any
    // drawing done as rows appear can cost (F-039).
    QScrollBar *bar = tree->verticalScrollBar();
    int pages = 0;
    for (int at = 0; at <= bar->maximum(); at += std::max(1, bar->pageStep())) {
        bar->setValue(at);
        QApplication::processEvents();
        ++pages;
    }
    qWarning("TIMING %d images: opened in %lld ms; %d rows expanded in %lld ms; %d pages "
             "scrolled in %lld ms",
             int(paths.size()), opened, rows, expanded, pages,
             clock.elapsed() - opened - expanded);
}

namespace {
// A Workbench icon, by hand: a 16 × 2 image of 2 planes, its top-left pixel
// pen 1 and bottom-right pen 2, saved by Workbench 2 or later.
QByteArray builtIcon() {
    QByteArray icon(78, '\0');
    icon[0] = char(0xE3);
    icon[1] = char(0x10);
    icon[3] = 1;
    icon[17] = 4;
    icon[25] = 1;
    icon[47] = 1;
    icon[48] = 3;
    icon[58] = char(0x80);
    QByteArray header(20, '\0');
    header[5] = 16;
    header[7] = 2;
    header[9] = 2;
    header[14] = 3;
    icon += header;
    icon += QByteArray("\x80\0\0\0\0\0\0\x01", 8);
    return icon;
}
}  // namespace

void TestMainWindow::infoFilesShowTheirOwnIconsAsTheyComeIntoView() {
    // F-039, Phase 7 stage 3: an `.info` file's own Workbench icon, drawn
    // when its row is on screen and not before.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("icons.adf"));
    QStringList files;
    for (int i = 0; i < 120; ++i) {
        const QString path = dir.filePath(QStringLiteral("f%1").arg(i, 3, 10, QLatin1Char('0')));
        writeFile(path, QByteArray("x"));
        files << path;
    }
    writeFile(dir.filePath(QStringLiteral("a.info")), builtIcon());
    writeFile(dir.filePath(QStringLiteral("zz.info")), builtIcon());
    files << dir.filePath(QStringLiteral("a.info")) << dir.filePath(QStringLiteral("zz.info"));
    MainWindow window;
    window.resize(900, 360);
    window.show();
    window.openImage(disk);
    auto *tree = browser(window);
    QCOMPARE(window.addFiles(tree->topLevelItem(0), files), 122);
    QApplication::processEvents();
    QTreeWidgetItem *top = childNamed(tree->topLevelItem(0), QStringLiteral("a.info"));
    QTreeWidgetItem *bottom = childNamed(tree->topLevelItem(0), QStringLiteral("zz.info"));
    QVERIFY(top && bottom);
    tree->scrollToItem(top);
    QApplication::processEvents();
    QApplication::processEvents();

    // On screen: drawn, the theme's generic icon replaced.
    QVERIFY(!top->data(0, tree::RoleIconPending).toBool());
    const QImage drawn = top->icon(0).pixmap(16).toImage();
    const QImage generic = bottom->icon(0).pixmap(16).toImage();
    QVERIFY2(drawn != generic, "the icon's own picture");
    // Off screen: not yet decoded.
    QVERIFY(bottom->data(0, tree::RoleIconPending).toBool());

    // Scrolled to, it is.
    tree->scrollToItem(bottom);
    QApplication::processEvents();
    QApplication::processEvents();
    QVERIFY(!bottom->data(0, tree::RoleIconPending).toBool());
    QCOMPARE(bottom->icon(0).pixmap(16).toImage(), drawn);
}

void TestMainWindow::commentsShowInTheirColumnAndTooltip() {
    // F-039 stage 4: a filenote, in an optional column and in the tooltip.
    QSettings().clear();
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("noted.adf"));
    writeFile(dir.filePath(QStringLiteral("noted")), QByteArray(900, 'n'));
    const QString saved = dir.filePath(QStringLiteral("saved.adf"));
    quint32 header = 0;
    {
        MainWindow window;
        window.openImage(disk);
        auto *tree = browser(window);
        QCOMPARE(window.addFiles(tree->topLevelItem(0), {dir.filePath(QStringLiteral("noted"))}), 1);
        header = childNamed(tree->topLevelItem(0), QStringLiteral("noted"))->data(0, tree::RoleBlock).toUInt();
        QVERIFY(window.saveImageAs(tree->topLevelItem(0), saved));
    }
    {
        // A comment, by hand — ADE writes none: its length at BSIZE-184, the
        // text after, the header resealed.
        QFile file(saved);
        QVERIFY(file.open(QIODevice::ReadWrite));
        file.seek(qint64(header) * 512);
        QByteArray block = file.read(512);
        const QByteArray text("Read me first");
        block[512 - 184] = char(text.size());
        block.replace(512 - 183, text.size(), text);
        for (int i = 20; i < 24; ++i) block[i] = 0;
        quint32 sum = 0;
        for (int i = 0; i < 512; i += 4) {
            sum += (quint32(quint8(block[i])) << 24) | (quint32(quint8(block[i + 1])) << 16) |
                   (quint32(quint8(block[i + 2])) << 8) | quint32(quint8(block[i + 3]));
        }
        const quint32 seal = 0u - sum;
        for (int k = 0; k < 4; ++k) block[20 + k] = char(seal >> (24 - 8 * k));
        file.seek(qint64(header) * 512);
        file.write(block);
    }
    MainWindow window;
    window.openImage(saved);
    auto *tree = browser(window);
    QTreeWidgetItem *noted = childNamed(tree->topLevelItem(0), QStringLiteral("noted"));
    QVERIFY(noted);
    QVERIFY(tree->isColumnHidden(tree::ColComment));
    QCOMPARE(noted->text(tree::ColComment), QStringLiteral("Read me first"));
    QVERIFY2(noted->toolTip(tree::ColName).contains(QStringLiteral("Comment: Read me first")),
             qPrintable(noted->toolTip(tree::ColName)));
    window.setColumnShown(tree::ColComment, true);
    QVERIFY(!tree->isColumnHidden(tree::ColComment));
    QSettings().clear();
}

void TestMainWindow::deletedFilesShowInTheirFoldersAndGoBack() {
    // F-039 stage 4: deleted entries in the folders they were in, greyed,
    // never an edit's target, put back from their menu.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("gone.adf"));
    writeFile(dir.filePath(QStringLiteral("top")), QByteArray(700, 't'));
    QVERIFY(QDir().mkpath(dir.filePath(QStringLiteral("Box"))));
    writeFile(dir.filePath(QStringLiteral("Box/inside")), QByteArray(1600, 'i'));
    MainWindow window;
    window.setDeleteConfirmation([](const QString &) { return true; });
    window.openImage(disk);
    auto *tree = browser(window);
    QCOMPARE(window.addFiles(tree->topLevelItem(0),
                             {dir.filePath(QStringLiteral("top")), dir.filePath(QStringLiteral("Box"))}),
             3);
    QTreeWidgetItem *box = childNamed(tree->topLevelItem(0), QStringLiteral("Box"));
    tree->expandItem(box);
    QVERIFY(window.deleteItem(childNamed(box, QStringLiteral("inside"))));
    QVERIFY(window.deleteItem(childNamed(tree->topLevelItem(0), QStringLiteral("top"))));
    QVERIFY(!childNamed(tree->topLevelItem(0), QStringLiteral("top")));

    window.setShowDeleted(true);
    QTreeWidgetItem *root = tree->topLevelItem(0);
    QTreeWidgetItem *top = childNamed(root, QStringLiteral("top"));
    QVERIFY2(top && top->data(0, tree::RoleDeleted).toBool(), "top, deleted, in the root");
    QVERIFY(!childNamed(root, QStringLiteral("inside")));
    box = childNamed(root, QStringLiteral("Box"));
    tree->expandItem(box);
    QTreeWidgetItem *inside = childNamed(box, QStringLiteral("inside"));
    QVERIFY2(inside && inside->data(0, tree::RoleDeleted).toBool(), "inside, in Box");
    QVERIFY(!(top->flags() & Qt::ItemIsDragEnabled));
    QVERIFY2(!window.deleteItem(top) && !window.renameItem(top, QStringLiteral("x")),
             "a deleted row is never an edit's target");

    const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS");
    if (!shots.isEmpty()) {
        window.resize(1000, 500);
        window.show();
        const QString wb = qEnvironmentVariable("ADE_GUI_SHOT_DISK");
        if (!wb.isEmpty()) {
            window.openImage(wb);
            window.setShowDeleted(false);
            window.setShowDeleted(true);
        }
        auto *query = window.findChild<QLineEdit *>();
        query->setText(QStringLiteral("inside"));
        QTest::qWait(300);
        QApplication::processEvents();
        tree->grab().save(shots + QStringLiteral("/stage4-light.png"));
        QPalette dark;
        dark.setColor(QPalette::Base, QColor(30, 30, 30));
        dark.setColor(QPalette::AlternateBase, QColor(40, 40, 42));
        dark.setColor(QPalette::Text, QColor(220, 220, 220));
        dark.setColor(QPalette::Highlight, QColor(38, 79, 120));
        dark.setColor(QPalette::HighlightedText, Qt::white);
        dark.setColor(QPalette::Window, QColor(37, 37, 38));
        dark.setColor(QPalette::WindowText, QColor(220, 220, 220));
        tree->setPalette(dark);
        query->setText(QStringLiteral("insid"));
        QTest::qWait(300);
        query->setText(QStringLiteral("inside"));
        QTest::qWait(300);
        tree->grab().save(shots + QStringLiteral("/stage4-dark.png"));
        query->clear();
        QTest::qWait(300);
        top = childNamed(tree->topLevelItem(0), QStringLiteral("top"));
    }

    // Put back from its row: live again, where it was.
    QVERIFY(window.putBackRow(top));
    top = childNamed(tree->topLevelItem(0), QStringLiteral("top"));
    QVERIFY(top && !top->data(0, tree::RoleDeleted).toBool());

    window.setShowDeleted(false);
    for (QTreeWidgetItemIterator it(tree); *it; ++it) {
        QVERIFY2(!(*it)->data(0, tree::RoleDeleted).toBool(), qPrintable((*it)->text(0)));
    }
}

void TestMainWindow::theSearchMarksMatchesInTheTreeAsItIsTyped() {
    // F-039 stage 4: rows already read whose names match what is typed are
    // marked, their folders opened to them; cleared with the box.
    QTemporaryDir dir;
    const QString disk = blankDisk(dir, QStringLiteral("find.adf"));
    QVERIFY(QDir().mkpath(dir.filePath(QStringLiteral("Box"))));
    writeFile(dir.filePath(QStringLiteral("Box/needle")), QByteArray("n"));
    writeFile(dir.filePath(QStringLiteral("hay")), QByteArray("h"));
    MainWindow window;
    window.openImage(disk);
    auto *tree = browser(window);
    QCOMPARE(window.addFiles(tree->topLevelItem(0),
                             {dir.filePath(QStringLiteral("Box")), dir.filePath(QStringLiteral("hay"))}),
             3);
    QTreeWidgetItem *box = childNamed(tree->topLevelItem(0), QStringLiteral("Box"));
    tree->expandItem(box);
    tree->collapseItem(box);
    auto *query = window.findChild<QLineEdit *>();
    QVERIFY(query);
    query->setText(QStringLiteral("NEED"));
    QTest::qWait(300);
    QTreeWidgetItem *needle = childNamed(box, QStringLiteral("needle"));
    QVERIFY(needle->data(0, tree::RoleMatch).toBool());
    QVERIFY(needle->background(0).style() != Qt::NoBrush);
    QVERIFY2(box->isExpanded(), "opened to its match");
    QVERIFY(!childNamed(tree->topLevelItem(0), QStringLiteral("hay"))->data(0, tree::RoleMatch).toBool());
    if (const QString shots = qEnvironmentVariable("ADE_GUI_SHOTS"); !shots.isEmpty()) {
        window.resize(900, 300);
        window.show();
        QApplication::processEvents();
        tree->grab().save(shots + QStringLiteral("/stage4-search.png"));
    }
    query->clear();
    QTest::qWait(300);
    QVERIFY(!needle->data(0, tree::RoleMatch).toBool());
    QCOMPARE(needle->background(0).style(), Qt::NoBrush);
}

void TestMainWindow::timingShowDeleted() {
    // What turning View ▸ Show deleted files on costs: every open disk carved
    // once, and the folders read so far given their deleted entries (F-039).
    const QString list = qEnvironmentVariable("ADE_GUI_TIMING");
    if (list.isEmpty()) QSKIP("ADE_GUI_TIMING names images to time");
    MainWindow window;
    window.resize(1200, 800);
    window.show();
    const QStringList paths = list.split(QLatin1Char(','));
    for (const QString &path : paths) window.openImage(path);
    QApplication::processEvents();
    QElapsedTimer clock;
    clock.start();
    window.setShowDeleted(true);
    int deleted = 0;
    for (QTreeWidgetItemIterator it(browser(window)); *it; ++it) {
        if ((*it)->data(0, tree::RoleDeleted).toBool()) ++deleted;
    }
    qWarning("TIMING show deleted over %d images: %d deleted rows in %lld ms", int(paths.size()),
             deleted, clock.elapsed());
}
