// 중복 실행 막기: 이미 떠 있는 것과 데이터 폴더에 쓸 수 없는 것을 나눔
#include "single.h"

#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QTest>

class TestSingle : public QObject {
    Q_OBJECT

private Q_SLOTS:
    void unwritableFolderIsExplained() {
        QTemporaryDir dir;
        QFile file(dir.filePath("file"));
        QVERIFY(file.open(QIODevice::WriteOnly));
        QString problem;
        // 파일 아래에는 폴더를 만들 수 없음(맥과 Windows 에서 같음)
        QVERIFY(!acquire("hsm-test-unwritable", "open", dir.filePath("file/data"), &problem));
        QVERIFY(!problem.isEmpty());
#ifdef Q_OS_MACOS
        const QString data = dir.filePath("locked");
        QVERIFY(QDir().mkdir(data));
        QVERIFY(QFile::setPermissions(data, QFileDevice::ReadOwner | QFileDevice::ExeOwner));
        problem.clear();
        QVERIFY(!acquire("hsm-test-unwritable", "open", data, &problem));
        QVERIFY(problem.contains("ermission"));
#endif
    }

    void secondRunIsSilent() {
        QTemporaryDir dir;
        QString problem;
        std::unique_ptr<Instance> first = acquire("hsm-test-second", "open", dir.path(), &problem);
        QVERIFY(first && problem.isEmpty());
        QVERIFY(!acquire("hsm-test-second", "open", dir.path(), &problem));
        QVERIFY(problem.isEmpty());
    }
};

QTEST_MAIN(TestSingle)
#include "test_single.moc"
