import unittest

from android_version import check, version


class AndroidVersionTest(unittest.TestCase):
    def test_upgrade_order_and_repeat_builds(self):
        tags = ["v1.1.4", "v1.1.5-rc.1", "v1.1.5-rc.2", "v1.1.5-rc.98", "v1.1.5",
                "v1.1.6-rc.1", "v1.1.999", "v1.2.0-rc.1", "v1.999.999", "v2.0.0-rc.1"]
        codes = [version(tag)[1] for tag in tags]
        self.assertEqual(codes, sorted(set(codes)))
        self.assertGreater(codes[0], 1)  # actual v1.1.4
        self.assertEqual(version("v1.1.5"), ("1.1.5", 100100599))
        self.assertEqual(version("v1.1.5-rc.1"), ("1.1.5-rc.1", 100100501))
        self.assertLess(version("v20.999.999")[1], 2_100_000_000)

    def test_tags_cannot_alias_another_build(self):
        for tag in ("", "1.1.5", "v1.1.05", "v1.1.5-rc.0", "v1.1.5-rc.01", "v1.1.5-rc.99",
                    "v1.1.5-rc.100", "v1.1.5-beta", "v21.0.0", "v0.1000.0", "v0.0.1000"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                version(tag)

    def test_signed_package_metadata(self):
        good = "package: name='dev.ggtts.ggtts_app' versionCode='100100599' versionName='1.1.5' compileSdkVersion='36'"
        check("v1.1.5", good + "\nsdkVersion:'24'\n")
        old = "package: name='dev.ggtts.ggtts_app' versionCode='1' versionName='1.0.0'"
        for tag, badging in [("v1.1.4", old), ("v1.1.5", old), ("v1.1.5-rc.1", good),
                             ("v1.1.5", good.replace("100100599", "1")),
                             ("v1.1.5", good.replace("1.1.5", "1.0.0")),
                             ("v1.1.5", good.replace("ggtts_app", "ggtts_app.test")),
                             ("v1.1.5", ""), ("v1.1.5", good + "\n" + good)]:
            with self.subTest(tag=tag, badging=badging), self.assertRaises(ValueError):
                check(tag, badging)


if __name__ == "__main__":
    unittest.main()
